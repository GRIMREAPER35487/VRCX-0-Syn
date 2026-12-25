//! `GroupModerationWorkspace.tsx` with `useGroupModerationTabData`,
//! `useGroupMembersPagination`, `useGroupModerationActionController` and
//! `GroupModerationTabPanel.tsx`: the tabs of one group's moderation.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui::{div, prelude::*, AnyElement, Context, Entity, Subscription, Window};
use gpui_component::input::{InputEvent, InputState};
use serde_json::Value;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant, Checkbox};
use vrcx_0_native_kit::data_table::{DataTable, DataTableState};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::input_state;
use vrcx_0_native_kit::layout::{user_facing_error, Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::{MenuEntry, MenuItem, Select};
use vrcx_0_native_kit::page::{
    empty_state, loading_state, toolbar_tabs, SegmentOption, ToolbarSearch,
};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, text_features, theme};

use super::ban_import;
use super::bulk::Bulk;
use super::fetch::{fetch_all, fetch_member_page, run_action, PAGE_SIZE};
use super::files::save_json;
use super::join_counts;
use super::logs::LogsPanel;
use super::perms::{has_group_permission, resolve_active_tab, role_names, tabs_for, Tab, TabInfo};
use super::rows::{row_label, row_search_text, row_user_id, staff_role_ids, Action};
use super::table::{columns, Shared};
use crate::dialogs::user::report;
use crate::entity::actions::toast;
use crate::entity::modal::{confirm, Confirm};
use crate::feed::table_store::TableStore;
use crate::revisions::{Seen, Topic};
use crate::session::Session;

const MEMBER_SEARCH_DEBOUNCE: Duration = Duration::from_millis(300);
/// `useGroupMembersPagination`: a search shorter than this loads nothing.
const MIN_SEARCH_LENGTH: usize = 3;

/// `RemoteTabStatus`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Running,
    Ready,
    Error,
}

/// The rows of a tab and how they loaded.
#[derive(Default)]
pub struct Rows {
    /// Shared with the toolbar's JSON button, so drawing copies no row.
    pub rows: Rc<Vec<Value>>,
    pub status: Status,
    pub error: String,
    pub request: u64,
    /// The reply to `request` has not arrived.
    pub pending: bool,
}

impl Rows {
    /// Makes the reply still awaited an old one. True when there was one.
    fn drop_pending(&mut self) -> bool {
        let pending = std::mem::take(&mut self.pending);
        if pending {
            self.request += 1;
        }
        pending
    }
}

/// What a tab's search keeps, worked out when its rows or search change.
#[derive(Default)]
struct Visible {
    count: usize,
    /// The non-empty user ids of the kept rows.
    ids: Vec<String>,
}

impl Visible {
    fn of(rows: &[Value]) -> Self {
        Self {
            count: rows.len(),
            ids: rows
                .iter()
                .map(row_user_id)
                .filter(|id| !id.is_empty())
                .collect(),
        }
    }
}

/// The paged members (`useGroupMemberPages`).
#[derive(Default)]
pub struct Members {
    pub rows: Rows,
    pub offset: usize,
    pub has_more: bool,
    pub loading_more: bool,
}

pub struct Workspace {
    pub(super) session: Entity<Session>,
    pub(super) group: Value,
    pub(super) group_id: String,
    pub(super) endpoint: String,
    pub(super) tabs: Vec<TabInfo>,
    pub(super) active: Option<Tab>,
    pub(super) shared: Rc<RefCell<Shared>>,
    pub(super) members: Members,
    pub(super) tab_rows: HashMap<Tab, Rows>,
    tables: HashMap<Tab, Entity<DataTableState<Value>>>,
    visible: HashMap<Tab, Visible>,
    /// Each table's saved layout and sorting (`group-moderation:<tab>`).
    stores: HashMap<Tab, TableStore>,
    member_input: Entity<InputState>,
    member_query: String,
    member_sort_desc: bool,
    member_role: String,
    debounce: u64,
    searches: HashMap<Tab, Entity<InputState>>,
    queries: HashMap<Tab, String>,
    pub(super) bulk: Bulk,
    logs: Entity<LogsPanel>,
    /// Members, bans or invites changed on another screen.
    pub(super) groups_seen: Seen,
    /// The ban import run already handled.
    import_run: String,
    _subs: Vec<Subscription>,
}

/// The tabs with a selection column.
fn selectable(tab: Tab) -> bool {
    matches!(tab, Tab::Members | Tab::Bans)
}

impl Workspace {
    pub fn new(
        session: Entity<Session>,
        group: Value,
        endpoint: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let group_id = group
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let tabs = tabs_for(Some(&group));
        let active = resolve_active_tab(Tab::Members, &tabs);
        let shared = Rc::new(RefCell::new(Shared {
            group: group.clone(),
            ..Default::default()
        }));
        let ws = cx.weak_entity();
        let mut tables = HashMap::new();
        let mut stores = HashMap::new();
        for tab in Tab::ALL.into_iter().filter(|t| *t != Tab::Logs) {
            let cols = columns(tab, selectable(tab), tab != Tab::Members, &ws, &shared);
            let table = cx.new(|_| {
                DataTableState::new(cols, Vec::new()).same_row(|a: &Value, b: &Value| {
                    let key = member_key(a);
                    !key.is_empty() && key == member_key(b)
                })
            });
            table.update(cx, |t, _| t.set_page_size(super::table::DEFAULT_PAGE_SIZE));
            let state = table.read(cx);
            stores.insert(
                tab,
                TableStore::new(
                    format!("group-moderation:{}", tab.value()),
                    &state.column_ids()[..],
                    state,
                )
                .without_page_size(),
            );
            tables.insert(tab, table);
        }
        let mut subs: Vec<Subscription> = Vec::new();
        subs.extend(super::table::apply_preferred_page_size(
            &session,
            tables.values().cloned().collect(),
            cx,
        ));
        for (tab, table) in &tables {
            let tab = *tab;
            subs.push(cx.observe(table, move |w, table, cx| {
                if let Some(store) = w.stores.get_mut(&tab) {
                    store.changed(&table, &w.session, cx);
                }
                cx.notify();
            }));
        }
        let member_input = input_state(&Self::search_placeholder(Tab::Members, cx), "", window, cx);
        subs.push(cx.subscribe_in(
            &member_input,
            window,
            |w, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value().to_string();
                    w.on_member_input(value, cx);
                }
            },
        ));
        vrcx_0_native_kit::i18n::on_locale_change(window, cx, |w: &mut Self, window, cx| {
            let text = Self::search_placeholder(Tab::Members, cx);
            w.member_input
                .update(cx, |input, cx| input.set_placeholder(text, window, cx));
            for (tab, input) in &w.searches {
                let text = Self::search_placeholder(*tab, cx);
                input.update(cx, |input, cx| input.set_placeholder(text, window, cx));
            }
            let text = t("dialog.group_member_moderation.note_placeholder", cx);
            w.bulk
                .note
                .update(cx, |note, cx| note.set_placeholder(text, window, cx));
        });
        let mut searches = HashMap::new();
        for tab in [Tab::Bans, Tab::Invites, Tab::Requests, Tab::Blocked] {
            let state = input_state(&Self::search_placeholder(tab, cx), "", window, cx);
            subs.push(cx.subscribe_in(
                &state,
                window,
                move |w, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        let value = input.read(cx).value().to_string();
                        if w.queries.get(&tab).map(String::as_str) != Some(value.as_str()) {
                            w.queries.insert(tab, value);
                            // A new search starts on its first matches.
                            if let Some(table) = w.tables.get(&tab) {
                                table.update(cx, |table, _| table.first_page());
                            }
                            w.sync_table(tab, cx);
                            cx.notify();
                        }
                    }
                },
            ));
            searches.insert(tab, state);
        }
        subs.push(cx.observe(&session, |w, _, cx| {
            w.update_batch_progress(cx);
            w.note_ban_import(cx);
        }));
        let group_name = group
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let staff = staff_role_ids(&group);
        let logs = cx.new(|cx| {
            LogsPanel::new(
                session.clone(),
                group_id.clone(),
                group_name,
                staff,
                window,
                cx,
            )
        });
        let bulk = Bulk::new(window, cx);
        // A run that finished before is already in what gets loaded.
        let import_run = session
            .read(cx)
            .ancillary
            .get("groupBanImportStatus")
            .and_then(|status| ban_import::finished_run(status, &group_id))
            .unwrap_or_default()
            .to_string();
        let mut workspace = Self {
            session,
            group,
            group_id,
            endpoint,
            tabs,
            active,
            shared,
            members: Members::default(),
            tab_rows: HashMap::new(),
            tables,
            visible: HashMap::new(),
            stores,
            member_input,
            member_query: String::new(),
            member_sort_desc: true,
            member_role: String::new(),
            debounce: 0,
            searches,
            queries: HashMap::new(),
            bulk,
            logs,
            groups_seen: Seen::new(Topic::Groups),
            import_run,
            _subs: subs,
        };
        workspace.read_tables(cx);
        workspace.load_active(cx);
        workspace
    }

    /// `usePersistedDataTableLayout`'s read: each tab's saved column order,
    /// sizes, visibility and sorting.
    fn read_tables(&mut self, cx: &mut Context<Self>) {
        for tab in Tab::ALL.into_iter().filter(|t| *t != Tab::Logs) {
            let Some(read) = self
                .stores
                .get(&tab)
                .and_then(|store| store.read(&self.session, cx))
            else {
                continue;
            };
            cx.spawn(async move |this, cx| {
                let saved = read.await;
                let _ = this.update(cx, |w, cx| {
                    let (Some(table), Some(store)) = (w.tables.get(&tab), w.stores.get_mut(&tab))
                    else {
                        return;
                    };
                    table.update(cx, |t, _| {
                        let size = t.rows_per_page();
                        store.apply(&saved, &[size], size, t);
                    });
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// `dialog.group.dynamic.search_value` with the tab's label.
    fn search_placeholder(tab: Tab, cx: &gpui::App) -> String {
        t_with(
            "dialog.group.dynamic.search_value",
            &[("value", t(tab.label_key(), cx).to_lowercase())],
            cx,
        )
        .to_string()
    }

    fn can_view_logs(&self) -> bool {
        self.tabs.iter().any(|t| t.tab == Tab::Logs && !t.disabled)
    }

    // ------------------------------------------------------------ Loading

    /// The effects keyed by the active tab and the reload token.
    pub(super) fn load_active(&mut self, cx: &mut Context<Self>) {
        let logs_active = self.active == Some(Tab::Logs);
        self.logs
            .update(cx, |logs, cx| logs.set_active(logs_active, cx));
        match self.active {
            Some(Tab::Members) => self.load_members_first(cx),
            Some(Tab::Logs) | None => {}
            Some(tab) => self.load_tab(tab, false, cx),
        }
        cx.notify();
    }

    /// Reads the active tab again, keeping its rows, selection and search
    /// until the replies arrive.
    pub(super) fn reload_quietly(&mut self, cx: &mut Context<Self>) {
        self.groups_seen.mark();
        match self.active {
            Some(Tab::Members) => self.refresh_members(cx),
            Some(Tab::Logs) => self.logs.update(cx, |logs, cx| logs.reload_quietly(cx)),
            Some(tab) => self.load_tab(tab, true, cx),
            None => {}
        }
    }

    /// A newer record of the group: its permissions, roles and name.
    pub(super) fn set_group(&mut self, group: Value, cx: &mut Context<Self>) {
        self.tabs = tabs_for(Some(&group));
        self.shared.borrow_mut().group = group.clone();
        let staff = staff_role_ids(&group);
        self.logs.update(cx, |logs, cx| logs.set_staff(staff, cx));
        self.group = group;
        // Deleted roles leave the bulk choice and the members filter.
        let role_gone = prune_roles(
            &role_names(&self.group),
            &mut self.bulk.role_ids,
            &mut self.member_role,
        );
        let active = resolve_active_tab(self.active.unwrap_or(Tab::Members), &self.tabs);
        if active != self.active {
            self.active = active;
            self.bulk.clear_form();
            self.load_active(cx);
        } else if role_gone && active == Some(Tab::Members) {
            self.load_members_first(cx);
        }
        for tab in Tab::ALL.into_iter().filter(|t| *t != Tab::Logs) {
            self.sync_table(tab, cx);
        }
        cx.notify();
    }

    /// A ban import finished, with or without its dialog still open.
    fn note_ban_import(&mut self, cx: &mut Context<Self>) {
        let status = self.session.read(cx).ancillary.get("groupBanImportStatus");
        let run = status.and_then(|status| ban_import::finished_run(status, &self.group_id));
        let Some((status, run)) = status.zip(run.filter(|run| *run != self.import_run)) else {
            return;
        };
        ban_import::note_banned(status, &self.group_id);
        self.import_run = run.to_string();
        crate::revisions::bump(Topic::Groups, cx);
    }

    /// Reads the loaded member pages again; a failure keeps the rows.
    fn refresh_members(&mut self, cx: &mut Context<Self>) {
        if self.members.rows.status != Status::Ready {
            self.load_members_first(cx);
            return;
        }
        let query = self.member_search();
        if !query.is_empty() && query.chars().count() < MIN_SEARCH_LENGTH {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.members.rows.request += 1;
        let request = self.members.rows.request;
        self.members.rows.pending = true;
        self.members.loading_more = false;
        let pages = self.members.offset.div_ceil(PAGE_SIZE).max(1);
        let (group_id, desc, role) = (
            self.group_id.clone(),
            self.member_sort_desc,
            self.member_role.clone(),
        );
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let mut rows: Vec<Value> = Vec::new();
                    let mut offset = 0;
                    let mut has_more = false;
                    for page in 0..pages {
                        let next = fetch_member_page(
                            h.clone(),
                            group_id.clone(),
                            query.clone(),
                            desc,
                            role.clone(),
                            page * PAGE_SIZE,
                        )
                        .await?;
                        offset += next.len();
                        has_more = next.len() >= PAGE_SIZE;
                        append_unique_members(&mut rows, next);
                        if !has_more {
                            break;
                        }
                    }
                    Ok::<_, String>((rows, offset, has_more))
                })
                .await;
            let _ = this.update(cx, |w, cx| {
                if w.members.rows.request != request {
                    return;
                }
                w.members.rows.pending = false;
                let Some(Ok((rows, offset, has_more))) = result else {
                    return;
                };
                w.members.rows.error.clear();
                w.members.rows.rows = Rc::new(rows);
                w.members.offset = offset;
                w.members.has_more = has_more;
                w.sync_table(Tab::Members, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// `reload`: refetches the active tab.
    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        if self.active == Some(Tab::Logs) {
            self.logs.update(cx, |logs, cx| logs.reload(cx));
        }
        self.load_active(cx);
    }

    /// `quiet`: a tab already loaded keeps showing its rows, also when the
    /// reload fails.
    fn load_tab(&mut self, tab: Tab, quiet: bool, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let state = self.tab_rows.entry(tab).or_default();
        state.request += 1;
        state.pending = true;
        let request = state.request;
        let quiet = quiet && state.status == Status::Ready;
        if !quiet {
            state.status = Status::Running;
            state.error.clear();
        }
        let group_id = self.group_id.clone();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move { fetch_all(h, tab, group_id).await })
                .await
                .unwrap_or_else(|| Err("The runtime stopped.".to_string()));
            let _ = this.update(cx, |w, cx| {
                let state = w.tab_rows.entry(tab).or_default();
                if state.request != request {
                    return;
                }
                state.pending = false;
                match result {
                    Ok(rows) => {
                        state.rows = Rc::new(rows);
                        state.status = Status::Ready;
                    }
                    Err(_) if quiet => {}
                    Err(message) => {
                        state.error = if message.is_empty() {
                            "Failed to load moderation data.".to_string()
                        } else {
                            message
                        };
                        state.status = Status::Error;
                    }
                }
                w.sync_table(tab, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn member_search(&self) -> String {
        self.member_query.trim().to_string()
    }

    /// `loadFirstPage` (and `reset` for the searches that load nothing).
    fn load_members_first(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.members.rows.request += 1;
        let request = self.members.rows.request;
        self.members.loading_more = false;
        self.members.rows.pending = false;
        self.members.rows.error.clear();
        let query = self.member_search();
        if !query.is_empty() && query.chars().count() < MIN_SEARCH_LENGTH {
            self.members.rows.rows = Rc::default();
            self.members.rows.status = Status::Ready;
            self.members.has_more = false;
            self.members.offset = 0;
            self.sync_table(Tab::Members, cx);
            return;
        }
        self.members.rows.status = Status::Running;
        self.members.rows.pending = true;
        let (group_id, desc, role) = (
            self.group_id.clone(),
            self.member_sort_desc,
            self.member_role.clone(),
        );
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    fetch_member_page(h, group_id, query, desc, role, 0).await
                })
                .await
                .unwrap_or_else(|| Err("The runtime stopped.".to_string()));
            let _ = this.update(cx, |w, cx| {
                if w.members.rows.request != request {
                    return;
                }
                w.members.rows.pending = false;
                match result {
                    Ok(page) => {
                        w.members.offset = page.len();
                        w.members.has_more = page.len() >= PAGE_SIZE;
                        w.members.rows.rows = Rc::new(page);
                        w.members.rows.status = Status::Ready;
                    }
                    Err(message) => {
                        w.members.rows.rows = Rc::default();
                        w.members.has_more = false;
                        let fallback = t("dialog.group.members.failed_to_load", cx);
                        w.members.rows.error = user_facing_error(&message, &fallback);
                        w.members.rows.status = Status::Error;
                    }
                }
                w.sync_table(Tab::Members, cx);
                cx.notify();
            });
        })
        .detach();
        self.sync_table(Tab::Members, cx);
    }

    /// `loadMore`.
    fn load_more_members(&mut self, cx: &mut Context<Self>) {
        if self.members.loading_more
            || !self.members.has_more
            || self.members.rows.status != Status::Ready
        {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let request = self.members.rows.request;
        let offset = self.members.offset;
        self.members.loading_more = true;
        self.members.rows.error.clear();
        let query = self.member_search();
        let (group_id, desc, role) = (
            self.group_id.clone(),
            self.member_sort_desc,
            self.member_role.clone(),
        );
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    fetch_member_page(h, group_id, query, desc, role, offset).await
                })
                .await
                .unwrap_or_else(|| Err("The runtime stopped.".to_string()));
            let _ = this.update(cx, |w, cx| {
                if w.members.rows.request != request {
                    return;
                }
                w.members.loading_more = false;
                match result {
                    Ok(page) => {
                        w.members.offset = offset + page.len();
                        w.members.has_more = page.len() >= PAGE_SIZE;
                        append_unique_members(Rc::make_mut(&mut w.members.rows.rows), page);
                    }
                    Err(message) => {
                        let fallback = t("dialog.group.members.failed_to_load", cx);
                        w.members.rows.error = user_facing_error(&message, &fallback);
                    }
                }
                w.sync_table(Tab::Members, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The members search field: debounced 300ms.
    fn on_member_input(&mut self, value: String, cx: &mut Context<Self>) {
        self.debounce += 1;
        let seq = self.debounce;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MEMBER_SEARCH_DEBOUNCE).await;
            let _ = this.update(cx, |w, cx| {
                if w.debounce != seq || w.member_query == value {
                    return;
                }
                w.member_query = value;
                if w.active == Some(Tab::Members) {
                    w.load_members_first(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    // -------------------------------------------------------------- Tables

    /// The rows the tab's table shows.
    fn tab_rows_filtered(&self, tab: Tab) -> Vec<Value> {
        if tab == Tab::Members {
            return self.members.rows.rows.to_vec();
        }
        let rows = self.loaded_rows(tab);
        let query = self
            .queries
            .get(&tab)
            .map(|q| q.trim().to_lowercase())
            .unwrap_or_default();
        rows.iter()
            .filter(|row| query.is_empty() || row_search_text(row, &self.group).contains(&query))
            .cloned()
            .collect()
    }

    pub(super) fn sync_table(&mut self, tab: Tab, cx: &mut Context<Self>) {
        let Some(table) = self.tables.get(&tab).cloned() else {
            return;
        };
        let rows = self.tab_rows_filtered(tab);
        self.visible.insert(tab, Visible::of(&rows));
        table.update(cx, |table, _| table.set_rows(rows));
    }

    /// The rows of the active tab (`rows`).
    pub(super) fn current_rows(&self) -> &[Value] {
        match self.active {
            Some(Tab::Members) => &self.members.rows.rows,
            Some(tab) => self.loaded_rows(tab),
            None => &[],
        }
    }

    /// [`Self::current_rows`] to keep without copying them.
    fn current_rows_shared(&self) -> Rc<Vec<Value>> {
        match self.active {
            Some(Tab::Members) => self.members.rows.rows.clone(),
            Some(tab) => self
                .tab_rows
                .get(&tab)
                .map(|r| r.rows.clone())
                .unwrap_or_default(),
            None => Rc::default(),
        }
    }

    /// The fetched rows of a non-members tab.
    fn loaded_rows(&self, tab: Tab) -> &[Value] {
        self.tab_rows
            .get(&tab)
            .map(|r| r.rows.as_slice())
            .unwrap_or_default()
    }

    // ----------------------------------------------------------- Selection

    pub(super) fn toggle_row(
        &mut self,
        tab: Tab,
        user_id: &str,
        checked: bool,
        cx: &mut Context<Self>,
    ) {
        if user_id.is_empty() {
            return;
        }
        {
            let mut shared = self.shared.borrow_mut();
            let set = shared.selected.entry(tab).or_default();
            if checked {
                set.insert(user_id.to_string());
            } else {
                set.remove(user_id);
            }
        }
        cx.notify();
    }

    fn visible_user_ids(&self, tab: Tab) -> &[String] {
        self.visible
            .get(&tab)
            .map(|v| v.ids.as_slice())
            .unwrap_or_default()
    }

    fn toggle_all_visible(&mut self, tab: Tab, checked: bool, cx: &mut Context<Self>) {
        {
            let mut shared = self.shared.borrow_mut();
            let set = shared.selected.entry(tab).or_default();
            for id in self.visible_user_ids(tab) {
                if checked {
                    set.insert(id.clone());
                } else {
                    set.remove(id);
                }
            }
        }
        cx.notify();
    }

    fn all_visible_selected(&self, tab: Tab) -> bool {
        let ids = self.visible_user_ids(tab);
        let shared = self.shared.borrow();
        !ids.is_empty() && ids.iter().all(|id| shared.is_selected(tab, id))
    }

    pub(super) fn clear_selection(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.shared
            .borrow_mut()
            .selected
            .insert(tab, HashSet::new());
        cx.notify();
    }

    /// `selectedRows`.
    pub(super) fn selected_rows(&self) -> Vec<&Value> {
        let Some(tab) = self.active else {
            return Vec::new();
        };
        let nothing = self
            .shared
            .borrow()
            .selected
            .get(&tab)
            .is_none_or(HashSet::is_empty);
        if nothing {
            return Vec::new();
        }
        self.current_rows()
            .iter()
            .filter(|row| self.shared.borrow().is_selected(tab, &row_user_id(row)))
            .collect()
    }

    // ------------------------------------------------------------- Actions

    /// `runAction`: confirm, call, drop the row, toast.
    pub(super) fn run_action(
        &mut self,
        tab: Tab,
        action: Action,
        row: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let user_id = row_user_id(&row);
        if user_id.is_empty() || !self.shared.borrow().action_key.is_empty() {
            return;
        }
        let label = t(action.label_key, cx).to_string();
        let options = Confirm {
            details: String::new(),
            title: t_with(
                "dialog.group.dynamic.value_group_user",
                &[("value", label.clone())],
                cx,
            )
            .to_string(),
            description: row_label(&row),
            confirm_text: label.clone(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: action.destructive,
        };
        let page = cx.weak_entity();
        confirm(
            options,
            move |ok, _, cx| {
                if ok {
                    let _ = page.update(cx, |w, cx| {
                        w.perform_action(tab, action, user_id, label, cx)
                    });
                }
            },
            window,
            cx,
        );
    }

    fn perform_action(
        &mut self,
        tab: Tab,
        action: Action,
        user_id: String,
        label: String,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.shared.borrow_mut().action_key =
            format!("{}:{}:{user_id}", tab.value(), action.key.value());
        let group_id = self.group_id.clone();
        let (key, uid) = (action.key, user_id.clone());
        let acted_group = group_id.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let member = uid.clone();
            let result = backend
                .call_async(move |h| async move { run_action(h, key, group_id, uid).await })
                .await
                .unwrap_or_else(|| Err("The runtime stopped.".to_string()));
            // Announced even if the workspace was left meanwhile.
            if result.is_ok() {
                cx.update(|cx| {
                    crate::revisions::note_members(&acted_group, [member]);
                    crate::revisions::bump(Topic::Groups, cx);
                    if tab == Tab::Requests {
                        join_counts::invalidate_group(&acted_group, cx);
                    }
                });
            }
            let _ = this.update(cx, |w, cx| {
                w.shared.borrow_mut().action_key.clear();
                match result {
                    Ok(()) => {
                        w.groups_seen.mark();
                        w.remove_row(tab, &user_id, cx);
                        // A list asked for before the action would put the
                        // row back: drop it and read again.
                        if w.drop_in_flight(tab) {
                            w.reload_quietly(cx);
                        }
                        toast(
                            ToastKind::Success,
                            t_with(
                                "dialog.group.dynamic.value_completed",
                                &[("value", label)],
                                cx,
                            ),
                            cx,
                        );
                    }
                    Err(message) => {
                        let title = if message.is_empty() {
                            t_with("dialog.group.toast.value_failed", &[("value", label)], cx)
                                .to_string()
                        } else {
                            message
                        };
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `removeRow` of the members pages and of the tab data.
    fn remove_row(&mut self, tab: Tab, user_id: &str, cx: &mut Context<Self>) {
        if tab == Tab::Members {
            let before = self.members.rows.rows.len();
            Rc::make_mut(&mut self.members.rows.rows).retain(|r| row_user_id(r) != user_id);
            let removed = before - self.members.rows.rows.len();
            self.members.offset = self.members.offset.saturating_sub(removed);
        } else {
            let state = self.tab_rows.entry(tab).or_default();
            Rc::make_mut(&mut state.rows).retain(|r| row_user_id(r) != user_id);
            state.status = Status::Ready;
            state.error.clear();
        }
        self.sync_table(tab, cx);
    }

    /// Forgets the tab's unanswered load. True when there was one.
    fn drop_in_flight(&mut self, tab: Tab) -> bool {
        if tab == Tab::Members {
            let more = std::mem::take(&mut self.members.loading_more);
            if more {
                self.members.rows.pending = true;
            }
            self.members.rows.drop_pending()
        } else {
            self.tab_rows.entry(tab).or_default().drop_pending()
        }
    }

    /// `showUserHistory`: the logs tab filtered to the user.
    fn show_user_history(&mut self, user: (String, String), cx: &mut Context<Self>) {
        self.logs.update(cx, |logs, cx| {
            logs.set_actor(None, cx);
            logs.set_target(Some(user), cx);
        });
        self.set_tab(Tab::Logs, cx);
    }

    fn set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        let Some(resolved) = resolve_active_tab(tab, &self.tabs) else {
            return;
        };
        if self.active != Some(resolved) {
            // The note and roles belong to one tab; a running batch goes on.
            self.bulk.clear_form();
        }
        self.active = Some(resolved);
        self.load_active(cx);
    }

    // ------------------------------------------------------------- Drawing

    fn toolbar(&self, tab: Tab, cx: &mut Context<Self>) -> AnyElement {
        let muted = theme(cx).palette().get("muted-foreground");
        let page = cx.weak_entity();
        let loading = if tab == Tab::Members {
            self.members.rows.status == Status::Running
        } else {
            self.tab_rows
                .get(&tab)
                .is_some_and(|r| r.status == Status::Running)
        };
        let rows = self.current_rows_shared();
        let (reload_page, import_page) = (page.clone(), page);
        let file = format!("{}_{}.json", self.group_id, tab.value());
        let has_rows = !rows.is_empty();
        let shown = self.visible.get(&tab).map_or(0, |v| v.count);
        let count: String = if tab == Tab::Members {
            shown.to_string()
        } else {
            format!("{shown}/{}", rows.len())
        };

        let mut left = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(
                Button::new("gm-refresh", t("common.actions.refresh", cx))
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .icon("refresh-cw")
                    .disabled(loading)
                    .on_click(move |_, _, cx| {
                        let _ = reload_page.update(cx, |w, cx| w.reload(cx));
                    }),
            )
            .child(
                Button::new("gm-json", "JSON")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .icon("download")
                    .disabled(!has_rows)
                    .on_click(move |_, _, cx| {
                        save_json(file.clone(), Value::Array(rows.to_vec()), cx);
                    }),
            );
        if tab == Tab::Bans && has_group_permission(&self.group, "group-bans-manage") {
            let session = self.session.clone();
            let group_id = self.group_id.clone();
            left = left.child(
                Button::new(
                    "gm-import-bans",
                    t("dialog.group_member_moderation.import_bans", cx),
                )
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon("upload")
                .on_click(move |_, window, cx| {
                    let page = import_page.clone();
                    ban_import::open(
                        &session,
                        &group_id,
                        move |cx| {
                            let _ =
                                page.update(cx, |_, cx| crate::revisions::bump(Topic::Groups, cx));
                        },
                        window,
                        cx,
                    );
                }),
            );
        }
        left = left.child(
            div()
                .text_size(px(text::SM))
                .text_color(muted)
                .font_features(text_features(&["tnum"]))
                .child(count),
        );
        if selectable(tab) {
            let page = cx.weak_entity();
            let all = self.all_visible_selected(tab);
            left = left.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(text::SM))
                    .child(
                        Checkbox::new("gm-select-all", all)
                            .disabled(self.visible_user_ids(tab).is_empty())
                            .on_change(move |checked, _, cx| {
                                let _ =
                                    page.update(cx, |w, cx| w.toggle_all_visible(tab, checked, cx));
                            }),
                    )
                    .child(t("dialog.group_member_moderation.select_all", cx)),
            );
        }

        let mut right = div().flex().flex_wrap().items_center().gap(px(8.));
        if tab == Tab::Members {
            let server_query_active = !self.member_search().is_empty();
            let (sort_page, role_page) = (cx.weak_entity(), cx.weak_entity());
            let sort = Select::new(
                "gm-member-sort",
                [
                    t("dialog.group.members.sorting.joined_at_desc", cx),
                    t("dialog.group.members.sorting.joined_at_asc", cx),
                ],
                if self.member_sort_desc { 0 } else { 1 },
                176.,
            )
            .small()
            .disabled(server_query_active)
            .on_change(move |index, _, cx| {
                let _ = sort_page.update(cx, |w, cx| {
                    w.member_sort_desc = index == 0;
                    w.load_members_first(cx);
                    cx.notify();
                });
            });
            right = right
                .child(ToolbarSearch::new("gm-member-search", &self.member_input))
                .child(div().relative().flex_none().child(sort));
            let roles = role_names(&self.group);
            if !roles.is_empty() {
                let mut ids = vec![String::new()];
                let mut labels = vec![t("dialog.group.label.all_roles", cx)];
                for (id, name) in roles {
                    ids.push(id);
                    labels.push(name.into());
                }
                let selected = ids.iter().position(|i| *i == self.member_role).unwrap_or(0);
                let select = Select::new("gm-member-role", labels, selected, 160.)
                    .small()
                    .disabled(server_query_active)
                    .on_change(move |index, _, cx| {
                        let id = ids.get(index).cloned().unwrap_or_default();
                        let _ = role_page.update(cx, |w, cx| {
                            w.member_role = id;
                            w.load_members_first(cx);
                            cx.notify();
                        });
                    });
                right = right.child(div().relative().flex_none().child(select));
            }
        } else if let Some(search) = self.searches.get(&tab) {
            right = right.child(ToolbarSearch::new(
                format!("gm-tab-search-{}", tab.value()),
                search,
            ));
        }
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(left)
            .child(right)
            .into_any_element()
    }

    fn table(&self, tab: Tab, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.tables.get(&tab) else {
            return div().into_any_element();
        };
        let empty = if tab == Tab::Members {
            if self.member_search().is_empty() {
                t("dialog.group.empty.no_rows", cx)
            } else {
                t("common.no_matching_records", cx)
            }
        } else if self.queries.get(&tab).is_some_and(|q| !q.trim().is_empty())
            && !self.current_rows().is_empty()
        {
            t("common.no_matching_records", cx)
        } else {
            t("dialog.group.empty.no_rows", cx)
        };
        let shared = self.shared.clone();
        let mut table = DataTable::new(format!("gm-table-{}", tab.value()), state)
            .empty_text(empty)
            .selected(move |row| shared.borrow().is_selected(tab, &row_user_id(row)));
        if tab == Tab::Members {
            table = table.unpaginated().virtualized();
        } else {
            table = table.page_sizes(super::table::page_sizes(&self.session, cx));
        }
        // `GroupModerationUserHistoryMenu`.
        let can_history = self.can_view_logs();
        let can_report = matches!(tab, Tab::Members | Tab::Bans | Tab::Requests);
        if can_history || can_report {
            let page = cx.weak_entity();
            table = table.row_menu(move |row, cx| {
                let id = row_user_id(row);
                if id.is_empty() {
                    return Vec::<MenuEntry>::new();
                }
                let name = row_label(row);
                let mut entries: Vec<MenuEntry> = Vec::new();
                if can_history {
                    let (page, id, name) = (page.clone(), id.clone(), name.clone());
                    entries.push(
                        MenuItem::new(t("dialog.group_member_moderation.group_history", cx))
                            .icon("history")
                            .on_select(move |_, cx| {
                                let user = (id.clone(), name.clone());
                                let _ = page.update(cx, |w, cx| w.show_user_history(user, cx));
                            })
                            .into(),
                    );
                }
                if can_report {
                    // Opens the report dialog; nothing is sent until its
                    // Report button is pressed.
                    entries.push(
                        MenuItem::new(t("dialog.user.actions.report_user", cx))
                            .icon("flag")
                            .destructive()
                            .on_select(move |window, cx| {
                                report::open(id.clone(), name.clone(), window, cx)
                            })
                            .into(),
                    );
                }
                entries
            });
        }
        table.size_full().into_any_element()
    }

    fn panel(&self, tab: Tab, cx: &mut Context<Self>) -> AnyElement {
        let (status, error) = if tab == Tab::Members {
            (self.members.rows.status, self.members.rows.error.clone())
        } else {
            self.tab_rows
                .get(&tab)
                .map(|r| (r.status, r.error.clone()))
                .unwrap_or((Status::Idle, String::new()))
        };
        let label = t(tab.label_key(), cx).to_lowercase();
        let title = t_with("dialog.group.dynamic.no_value", &[("value", label)], cx);
        let body: AnyElement = if status == Status::Running {
            loading_state(
                "gm-loading",
                t("common.loading", cx),
                EmptyVariant::Panel,
                cx,
            )
            .into_any_element()
        } else if !error.is_empty() {
            empty_state(title, Some(&error), EmptyVariant::Panel, cx).into_any_element()
        } else {
            self.table(tab, cx)
        };
        let show_footer = status != Status::Running && error.is_empty() && tab == Tab::Members;
        let page = cx.weak_entity();
        let footer = show_footer.then(|| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(text::SM))
                        .text_color(theme(cx).palette().get("muted-foreground"))
                        .font_features(text_features(&["tnum"]))
                        .child(t_with(
                            "dialog.group_member_moderation.loaded_count",
                            &[("count", self.members.rows.rows.len().to_string())],
                            cx,
                        )),
                )
                .child(
                    Button::new("gm-load-more", t("common.load_more", cx))
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .loading(self.members.loading_more)
                        .disabled(!self.members.has_more)
                        .on_click(move |_, _, cx| {
                            let _ = page.update(cx, |w, cx| w.load_more_members(cx));
                        }),
                )
        });
        let toolbar = self.toolbar(tab, cx);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(12.))
            .pt(px(16.))
            .child(toolbar)
            .child(div().flex_1().min_h_0().child(body))
            .children(footer)
            .into_any_element()
    }
}

/// Drops the chosen roles the group no longer has. True when the members
/// filter was one of them.
fn prune_roles(roles: &[(String, String)], chosen: &mut Vec<String>, filter: &mut String) -> bool {
    let exists = |id: &String| roles.iter().any(|(role, _)| role == id);
    chosen.retain(exists);
    let gone = !filter.is_empty() && !exists(filter);
    if gone {
        filter.clear();
    }
    gone
}

/// `appendUniqueMemberRows`.
fn append_unique_members(rows: &mut Vec<Value>, page: Vec<Value>) {
    let mut seen: HashSet<String> = rows.iter().map(member_key).collect();
    for row in page {
        let key = member_key(&row);
        if key.is_empty() || seen.insert(key) {
            rows.push(row);
        }
    }
}

/// `groupMemberRowKey`.
fn member_key(row: &Value) -> String {
    row.get("userId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            row.get("user")
                .and_then(|u| u.get("id"))
                .and_then(Value::as_str)
        })
        .or_else(|| row.get("id").and_then(Value::as_str))
        .unwrap_or_default()
        .to_string()
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.groups_seen.changed() {
            self.reload_quietly(cx);
        }
        let Some(active) = self.active else {
            return Empty::new(t("dialog.group_member_moderation.no_permission", cx))
                .variant(EmptyVariant::Panel)
                .into_any_element();
        };
        let options: Vec<SegmentOption> = self
            .tabs
            .iter()
            .map(|info| SegmentOption::new(t(info.tab.label_key(), cx)).dimmed(info.disabled))
            .collect();
        let selected = self.tabs.iter().position(|i| i.tab == active).unwrap_or(0);
        let page = cx.weak_entity();
        let tabs = toolbar_tabs("gm-tabs", &options, selected, move |index, _, cx| {
            let _ = page.update(cx, |w, cx| {
                if let Some(info) = w.tabs.get(index).copied() {
                    if !info.disabled {
                        w.set_tab(info.tab, cx);
                    }
                }
            });
        });
        let bulk = self.bulk_panel(active, window, cx);
        let content: AnyElement = if active == Tab::Logs {
            self.logs.clone().into_any_element()
        } else {
            self.panel(active, cx)
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(div().flex().flex_none().child(tabs))
            .children(bulk)
            .child(content)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleted_roles_are_pruned() {
        let roles = [("a".to_string(), "A".to_string())];
        let mut chosen = vec!["a".to_string(), "b".to_string()];
        let mut filter = "b".to_string();
        assert!(prune_roles(&roles, &mut chosen, &mut filter));
        assert_eq!(chosen, ["a"]);
        assert!(filter.is_empty());
        assert!(!prune_roles(&roles, &mut chosen, &mut filter));
    }

    #[test]
    fn visible_rows_count_all_but_list_only_known_users() {
        let rows = [
            serde_json::json!({ "userId": "usr_a" }),
            serde_json::json!({}),
        ];
        let visible = Visible::of(&rows);
        assert_eq!(visible.count, 2);
        assert_eq!(visible.ids, ["usr_a"]);
    }

    #[test]
    fn only_an_awaited_reply_is_made_old() {
        let mut rows = Rows::default();
        assert!(!rows.drop_pending());
        assert_eq!(rows.request, 0);
        rows.pending = true;
        assert!(rows.drop_pending());
        assert_eq!(rows.request, 1);
        assert!(!rows.pending);
    }
}
