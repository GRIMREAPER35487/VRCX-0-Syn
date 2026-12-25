//! The group dialog's Members tab: `GroupMembersPanel` (`GroupMembersPanel.tsx`:
//! the search box, the All / Friends toggle, refresh, the export menu, the
//! role sections of `bucketRows` with their `MemberTileGrid` of
//! `GroupMemberTile`s, the search results and the load-more footer) with
//! `GroupListState`, over `useGroupDialogMembers` (`useGroupMemberPages`,
//! the staff-role pages, the debounced search) and `useFriendMemberIds`.
//!
//! The merged and bucketed rows are cached ([`ViewKey`]), and the tile grids
//! ([`windowed_grid`]) draw only the rows near the viewport.
//!
//! Export (`exportMembers`) writes the rows to a JSON file picked with the
//! platform's save dialog. The web's `IntersectionObserver` on the footer
//! is a check of the footer's bounds against the scroll area's clip in
//! prepaint.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    canvas, div, point, prelude::*, relative, size, AnyElement, App, AvailableSpace, Bounds,
    Context, Element, ElementId, Entity, GlobalElementId, InspectorElementId, LayoutId, Pixels,
    SharedString, Style, Subscription, Window,
};
use gpui_component::input::InputEvent;
use serde_json::{json, Value};
use vrcx_0_native_kit::components::ToggleGroup;
use vrcx_0_native_kit::components::{icon, spinner_sized, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::entity_dialog::{auto_fill_columns, entity_dialog_tab_content};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::{user_facing_error, Empty};
use vrcx_0_native_kit::overlay::{MenuItem, Tooltip};
use vrcx_0_native_kit::page::{
    toolbar_overflow_menu, toolbar_refresh_button, toolbar_search_state, ToolbarSearch,
};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px, zoom};
use vrcx_0_native_kit::theme::{radius_lg, theme, Palette};

use super::{response_json, GroupDialog};
use crate::entity::actions::{open_user, toast};
use crate::entity::json::rows_of;
use crate::entity::user::{image_url, UserListItem};

/// `VRCHAT_API_DEFAULT_PAGE_SIZE`.
const PAGE_SIZE: usize = 100;
/// `SEARCH_DEBOUNCE_MS`.
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(300);
/// `STAFF_ROLE_FETCH_LIMIT`.
const STAFF_ROLE_FETCH_LIMIT: usize = 4;
/// `VRCHAT_PROFILE_MAX_PAGES`.
const MAX_PAGES: usize = 50;
/// `ROLE_CHIP_LIMIT`.
const ROLE_CHIP_LIMIT: usize = 2;
/// `BASE_BUCKET_KEY`.
const BASE_BUCKET_KEY: &str = "members";
/// `AUTO_COLLAPSE_COUNT`.
const AUTO_COLLAPSE_COUNT: usize = 100;
/// `MemberTileGrid`'s `minmax(11rem,1fr)` and `gap-1`.
const TILE_MIN_WIDTH: f32 = 176.;
const TILE_GAP: f32 = 4.;
/// A tile row's height before it is drawn: the border, `py-1.5` and the
/// 40px avatar. Wrapped role chips make a row taller.
const TILE_ROW_ESTIMATE: f32 = 54.;
/// How far past the viewport tile rows are still drawn.
const OVERSCAN: f32 = 400.;

/// `RemoteTabStatus`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Status {
    #[default]
    Idle,
    Running,
    Ready,
    Error,
}

/// This tab's state, kept on the dialog (`GroupDialog::members`):
/// `useGroupMemberPages` and `useGroupDialogMembers` plus the panel's own
/// `viewMode` and `toggled`.
#[derive(Default)]
pub(super) struct MembersState {
    started: bool,
    /// `pages.status`, `.error`, `.rows`, `.hasMore`, `.loadingMore`.
    status: Status,
    error: String,
    rows: Vec<Value>,
    has_more: bool,
    loading_more: bool,
    offset: usize,
    request: u64,
    /// `staffRows` and its in-flight requests.
    staff_rows: Vec<Value>,
    staff_request: u64,
    staff_parts: Vec<Option<Vec<Value>>>,
    staff_pending: usize,
    /// The roles the staff rows were read for.
    staff_ids: Vec<String>,
    /// `query`, `searchRows`, `searchStatus`, `searchError`.
    query: String,
    search_rows: Vec<Value>,
    search_status: Status,
    search_error: String,
    search_request: u64,
    search: Option<Entity<gpui_component::input::InputState>>,
    _search_sub: Option<Subscription>,
    /// `viewMode === 'friends'`.
    friends_only: bool,
    /// `toggled`: `<viewMode>:<bucket key>`.
    toggled: HashSet<String>,
    exporting: bool,
    /// A role changed and the list has not been read again.
    roles_changed: bool,
    /// Bumped by each change of `rows`, `staff_rows` or `search_rows`.
    revision: u64,
    /// The rows as drawn, and what they were built from.
    view: Option<(ViewKey, Rc<ViewData>)>,
}

// ------------------------------------------------------------ Rows

fn text<'a>(v: Option<&'a Value>, k: &str) -> &'a str {
    v.and_then(|v| v.get(k))
        .and_then(Value::as_str)
        .unwrap_or("")
}

/// `groupMemberUserId`.
fn member_user_id(row: &Value) -> &str {
    let own = text(Some(row), "userId");
    if own.is_empty() {
        text(row.get("user"), "id")
    } else {
        own
    }
}

/// `groupMemberRowKey`.
fn member_key(row: &Value) -> &str {
    let id = member_user_id(row);
    if id.is_empty() {
        text(Some(row), "id")
    } else {
        id
    }
}

/// `appendUniqueMemberRows`.
fn append_unique<'a>(
    current: impl IntoIterator<Item = &'a Value>,
    incoming: impl IntoIterator<Item = &'a Value>,
) -> Vec<&'a Value> {
    let mut out: Vec<&'a Value> = current.into_iter().collect();
    let mut seen: HashSet<&'a str> = out
        .iter()
        .map(|r| member_key(r))
        .filter(|k| !k.is_empty())
        .collect();
    for row in incoming {
        let key = member_key(row);
        if key.is_empty() || seen.insert(key) {
            out.push(row);
        }
    }
    out
}

fn owned_unique(current: &[Value], incoming: Vec<Value>) -> Vec<Value> {
    let mut out = current.to_vec();
    let mut seen: HashSet<String> = out
        .iter()
        .map(|r| member_key(r).to_string())
        .filter(|k| !k.is_empty())
        .collect();
    for row in incoming {
        let key = member_key(&row).to_string();
        if key.is_empty() || seen.insert(key) {
            out.push(row);
        }
    }
    out
}

/// A staff role (`StaffRole`).
#[derive(PartialEq)]
struct Role {
    id: String,
    name: String,
}

/// `rankedRoles`.
fn ranked_roles(group: Option<&Value>) -> Vec<Role> {
    let mut roles: Vec<(f64, Role)> = group
        .and_then(|g| g.get("roles"))
        .and_then(Value::as_array)
        .map(|roles| {
            roles
                .iter()
                .filter(|role| {
                    !text(Some(role), "id").is_empty()
                        && (role.get("isManagementRole").and_then(Value::as_bool) == Some(true)
                            || role
                                .get("permissions")
                                .and_then(Value::as_array)
                                .is_some_and(|p| !p.is_empty()))
                })
                .map(|role| {
                    (
                        role.get("order")
                            .and_then(Value::as_f64)
                            .unwrap_or(f64::MAX),
                        Role {
                            id: text(Some(role), "id").to_string(),
                            name: text(Some(role), "name").to_string(),
                        },
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    roles.sort_by(|a, b| a.0.total_cmp(&b.0));
    roles.into_iter().map(|(_, r)| r).collect()
}

/// `staffRoleIdsOf`.
fn staff_role_ids(group: Option<&Value>) -> Vec<String> {
    ranked_roles(group).into_iter().map(|r| r.id).collect()
}

/// `roleLabel`.
fn role_label(name: &str, cx: &App) -> String {
    let key = match name {
        "Group Owner" => "dialog.group.role_name.group_owner",
        "Everyone" => "dialog.group.role_name.everyone",
        "Member" => "dialog.group.role_name.member",
        _ => return name.to_string(),
    };
    t(key, cx).to_string()
}

/// `MemberBucket`.
struct Bucket<'a> {
    key: String,
    title: String,
    role_id: Option<String>,
    rows: Vec<&'a Value>,
}

/// `bucketRows`.
fn bucket_rows<'a>(
    rows: &[&'a Value],
    roles: &[(Role, String)],
    everyone: &str,
) -> Vec<Bucket<'a>> {
    let mut by_role: HashMap<&str, Vec<&'a Value>> = HashMap::new();
    let mut base: Vec<&'a Value> = Vec::new();
    for row in rows {
        let role_ids = strings(row.get("roleIds"));
        match roles
            .iter()
            .find(|(role, _)| role_ids.iter().any(|id| *id == role.id))
        {
            Some((role, _)) => by_role.entry(role.id.as_str()).or_default().push(row),
            None => base.push(row),
        }
    }
    let mut buckets = Vec::new();
    for (role, label) in roles {
        if let Some(list) = by_role.remove(role.id.as_str()).filter(|l| !l.is_empty()) {
            buckets.push(Bucket {
                key: role.id.clone(),
                title: label.clone(),
                role_id: Some(role.id.clone()),
                rows: list,
            });
        }
    }
    buckets.push(Bucket {
        key: BASE_BUCKET_KEY.to_string(),
        title: everyone.to_string(),
        role_id: None,
        rows: base,
    });
    buckets
}

fn strings(v: Option<&Value>) -> Vec<&str> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

/// `getGroupRowLabel` for a member row.
fn row_label(row: &Value) -> String {
    let user = row.get("user").filter(|u| u.is_object());
    [
        text(Some(row), "title"),
        text(user, "displayName"),
        text(Some(row), "displayName"),
        text(Some(row), "name"),
        text(Some(row), "imageUrl"),
    ]
    .into_iter()
    .map(str::trim)
    .find(|v| !v.is_empty())
    .unwrap_or("\u{2014}")
    .to_string()
}

/// `getGroupRowImage(row, 'members')`: `userImage(row.user ?? row, 64)`.
fn row_image(row: &Value, endpoint: &str) -> String {
    let source = row.get("user").filter(|u| u.is_object()).unwrap_or(row);
    let url = text(Some(source), "iconUrl");
    if url.is_empty() {
        String::new()
    } else {
        image_url(url, 64, endpoint)
    }
}

// ------------------------------------------------------------ Loading

/// `getGroupMembers({ groupId, n, offset, roleId })`: `appVrchatGroupMembersGet`.
async fn fetch_page(
    h: std::sync::Arc<vrcx_0_runtime_host_desktop::DesktopRuntimeHostState>,
    group_id: String,
    offset: usize,
    role_id: String,
) -> Result<Vec<Value>, String> {
    let input = serde_json::from_value(json!({
        "groupId": group_id,
        "n": PAGE_SIZE,
        "offset": offset,
        "sort": "joinedAt:desc",
        "roleId": role_id,
    }))
    .map_err(|e| e.to_string())?;
    let response = h.groups().members(input).await.map_err(|e| e.to_string())?;
    let body = response_json(&response, "VRChat group request failed")?;
    Ok(rows_of(&body, "members"))
}

/// `getGroupMembersSearch({ groupId, query, n })`: `appVrchatGroupMembersSearch`.
async fn fetch_search(
    h: std::sync::Arc<vrcx_0_runtime_host_desktop::DesktopRuntimeHostState>,
    group_id: String,
    query: String,
) -> Result<Vec<Value>, String> {
    let input = serde_json::from_value(json!({
        "groupId": group_id,
        "n": PAGE_SIZE,
        "offset": 0,
        "query": query,
    }))
    .map_err(|e| e.to_string())?;
    let response = h
        .groups()
        .search_members(input)
        .await
        .map_err(|e| e.to_string())?;
    let body = response_json(&response, "VRChat group request failed")?;
    Ok(rows_of(&body, "results"))
}

/// `getAllGroupMembers` (`collectPages`).
async fn fetch_all(
    h: std::sync::Arc<vrcx_0_runtime_host_desktop::DesktopRuntimeHostState>,
    group_id: String,
) -> Result<Vec<Value>, String> {
    let mut rows = Vec::new();
    for page in 0..MAX_PAGES {
        let next = fetch_page(h.clone(), group_id.clone(), page * PAGE_SIZE, String::new()).await?;
        let len = next.len();
        rows.extend(next);
        if len < PAGE_SIZE {
            break;
        }
    }
    Ok(rows)
}

/// `loadFirstPage`.
fn load_first_page(d: &mut GroupDialog, cx: &mut Context<GroupDialog>) {
    d.members.request += 1;
    let request = d.members.request;
    d.members.loading_more = false;
    d.members.error.clear();
    d.members.status = Status::Running;
    let id = d.group_id.clone();
    d.run(
        cx,
        move |h| fetch_page(h, id, 0, String::new()),
        move |d, result: Result<Vec<Value>, String>, cx| {
            if d.members.request != request {
                return;
            }
            let m = &mut d.members;
            match result {
                Ok(page) => {
                    m.offset = page.len();
                    m.has_more = page.len() >= PAGE_SIZE;
                    m.rows = page;
                    m.revision += 1;
                    m.status = Status::Ready;
                }
                Err(e) => {
                    m.rows.clear();
                    m.revision += 1;
                    m.has_more = false;
                    m.error = user_facing_error(&e, &t("dialog.group.members.failed_to_load", cx));
                    m.status = Status::Error;
                }
            }
            cx.notify();
        },
    );
    cx.notify();
}

/// `loadMore`.
fn load_more(d: &mut GroupDialog, cx: &mut Context<GroupDialog>) {
    let m = &mut d.members;
    if m.loading_more || !m.has_more || m.status != Status::Ready {
        return;
    }
    let request = m.request;
    let offset = m.offset;
    m.loading_more = true;
    m.error.clear();
    let id = d.group_id.clone();
    d.run(
        cx,
        move |h| fetch_page(h, id, offset, String::new()),
        move |d, result: Result<Vec<Value>, String>, cx| {
            if d.members.request != request {
                return;
            }
            let m = &mut d.members;
            match result {
                Ok(page) => {
                    m.offset = offset + page.len();
                    m.has_more = page.len() >= PAGE_SIZE;
                    m.rows = owned_unique(&m.rows, page);
                    m.revision += 1;
                }
                Err(e) => {
                    m.error = user_facing_error(&e, &t("dialog.group.members.failed_to_load", cx));
                }
            }
            m.loading_more = false;
            cx.notify();
        },
    );
    cx.notify();
}

/// The staff roles [`load_staff`] reads.
fn staff_fetch_ids(group: Option<&Value>) -> Vec<String> {
    staff_role_ids(group)
        .into_iter()
        .take(STAFF_ROLE_FETCH_LIMIT)
        .collect()
}

/// The group record arrived or changed: a list already started reads the
/// staff again when the staff roles differ from the ones it read (a seed
/// has no roles).
pub(super) fn sync_staff(d: &mut GroupDialog, cx: &mut Context<GroupDialog>) {
    if d.members.started && staff_fetch_ids(d.group.as_ref()) != d.members.staff_ids {
        load_staff(d, cx);
    }
}

/// `loadStaff`: the first page of each staff role (up to four).
fn load_staff(d: &mut GroupDialog, cx: &mut Context<GroupDialog>) {
    d.members.staff_request += 1;
    let request = d.members.staff_request;
    let ids = staff_fetch_ids(d.group.as_ref());
    d.members.staff_ids = ids.clone();
    if ids.is_empty() {
        d.members.staff_rows.clear();
        d.members.revision += 1;
        d.members.staff_pending = 0;
        return;
    }
    d.members.staff_pending = ids.len();
    d.members.staff_parts = (0..ids.len()).map(|_| None).collect();
    for (index, role_id) in ids.into_iter().enumerate() {
        let group_id = d.group_id.clone();
        d.run(
            cx,
            move |h| fetch_page(h, group_id, 0, role_id),
            move |d, result: Result<Vec<Value>, String>, cx| {
                let m = &mut d.members;
                if m.staff_request != request || index >= m.staff_parts.len() {
                    return;
                }
                m.staff_parts[index] = result.ok();
                m.staff_pending = m.staff_pending.saturating_sub(1);
                // Every role failing keeps the rows shown.
                if m.staff_pending == 0 && m.staff_parts.iter().any(Option::is_some) {
                    let mut merged: Vec<Value> = Vec::new();
                    for part in m.staff_parts.iter().flatten() {
                        merged = owned_unique(&merged, part.clone());
                    }
                    m.staff_rows = merged;
                    m.revision += 1;
                    cx.notify();
                }
            },
        );
    }
}

/// `refresh(force)`.
fn refresh(d: &mut GroupDialog, cx: &mut Context<GroupDialog>) {
    d.members.search_error.clear();
    load_staff(d, cx);
    load_first_page(d, cx);
}

/// A role changed; [`reload_after_role_change`] reads the list again.
pub(super) fn roles_changed(d: &mut GroupDialog) {
    d.members.roles_changed = true;
}

/// After the group reload that follows a role change: a list already loaded
/// reads its rows, role buckets and search again.
pub(super) fn reload_after_role_change(d: &mut GroupDialog, cx: &mut Context<GroupDialog>) {
    if std::mem::take(&mut d.members.roles_changed) {
        reload_loaded(d, cx);
    }
}

/// How many pages cover the rows loaded so far.
fn pages_loaded(offset: usize) -> usize {
    offset.div_ceil(PAGE_SIZE).clamp(1, MAX_PAGES)
}

/// A list already started reads its rows, role buckets and search again,
/// keeping what it shows until the replies arrive.
pub(super) fn reload_loaded(d: &mut GroupDialog, cx: &mut Context<GroupDialog>) {
    if !d.members.started {
        return;
    }
    load_staff(d, cx);
    reload_pages(d, cx);
    let query = std::mem::take(&mut d.members.query);
    set_query(d, query, cx);
}

/// Reads the loaded pages again; a failure keeps the rows.
fn reload_pages(d: &mut GroupDialog, cx: &mut Context<GroupDialog>) {
    if d.members.status != Status::Ready {
        load_first_page(d, cx);
        return;
    }
    d.members.request += 1;
    let request = d.members.request;
    d.members.loading_more = false;
    let pages = pages_loaded(d.members.offset);
    let id = d.group_id.clone();
    d.run(
        cx,
        move |h| async move {
            let mut rows: Vec<Value> = Vec::new();
            let mut offset = 0;
            let mut has_more = false;
            for page in 0..pages {
                let next =
                    fetch_page(h.clone(), id.clone(), page * PAGE_SIZE, String::new()).await?;
                offset += next.len();
                has_more = next.len() >= PAGE_SIZE;
                rows = owned_unique(&rows, next);
                if !has_more {
                    break;
                }
            }
            Ok::<_, String>((rows, offset, has_more))
        },
        move |d, result: Result<(Vec<Value>, usize, bool), String>, cx| {
            if d.members.request != request {
                return;
            }
            if let Ok((rows, offset, has_more)) = result {
                let m = &mut d.members;
                m.rows = rows;
                m.offset = offset;
                m.has_more = has_more;
                m.revision += 1;
                cx.notify();
            }
        },
    );
}

/// `setQuery`, with the search effect: a request after `SEARCH_DEBOUNCE`.
fn set_query(d: &mut GroupDialog, value: String, cx: &mut Context<GroupDialog>) {
    let previous = d.members.query.trim().to_string();
    let trimmed = value.trim().to_string();
    d.members.query = value;
    cx.notify();
    if previous == trimmed {
        return;
    }
    d.members.search_error.clear();
    d.members.search_request += 1;
    let request = d.members.search_request;
    if trimmed.is_empty() {
        d.members.search_rows.clear();
        d.members.revision += 1;
        d.members.search_status = Status::Idle;
        return;
    }
    d.members.search_status = Status::Running;
    cx.spawn(async move |this, cx| {
        cx.background_executor().timer(SEARCH_DEBOUNCE).await;
        let _ = this.update(cx, |d, cx| {
            if d.members.search_request != request {
                return;
            }
            let id = d.group_id.clone();
            d.run(
                cx,
                move |h| fetch_search(h, id, trimmed),
                move |d, result: Result<Vec<Value>, String>, cx| {
                    let m = &mut d.members;
                    if m.search_request != request {
                        return;
                    }
                    match result {
                        Ok(rows) => {
                            m.search_rows = rows;
                            m.revision += 1;
                            m.search_status = Status::Ready;
                            m.search_error.clear();
                        }
                        Err(e) => {
                            m.search_rows.clear();
                            m.revision += 1;
                            m.search_status = Status::Error;
                            m.search_error = user_facing_error(
                                &e,
                                &t("dialog.group.members.failed_to_search", cx),
                            );
                        }
                    }
                    cx.notify();
                },
            );
        });
    })
    .detach();
}

/// The first draw: the search field and `loadForActiveKey`.
fn ensure_started(d: &mut GroupDialog, window: &mut Window, cx: &mut Context<GroupDialog>) {
    if d.members.started {
        return;
    }
    d.members.started = true;
    let placeholder = t("dialog.group.members.search", cx).to_string();
    let search = toolbar_search_state(Some(&placeholder), window, cx);
    let sub = cx.subscribe_in(
        &search,
        window,
        |d: &mut GroupDialog, input, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                let value = input.read(cx).value().to_string();
                set_query(d, value, cx);
            }
        },
    );
    d.members.search = Some(search);
    d.members._search_sub = Some(sub);
    refresh(d, cx);
}

// ------------------------------------------------------------ Export

/// `exportMembers(scope)`: `downloadJsonFile(`${group.id}_members.json`, rows)`.
fn export(d: &mut GroupDialog, all: bool, cx: &mut Context<GroupDialog>) {
    if d.members.exporting {
        return;
    }
    let file_name = format!("{}_members.json", d.group_id);
    d.members.exporting = true;
    if !all {
        let rows: Vec<Value> = visible_rows(d).into_iter().cloned().collect();
        save_json(file_name, rows, cx);
        return;
    }
    let request = d.members.request;
    let id = d.group_id.clone();
    d.run(
        cx,
        move |h| fetch_all(h, id),
        move |d, result: Result<Vec<Value>, String>, cx| match result {
            Ok(rows) => {
                if d.members.request == request {
                    d.members.offset = rows.len();
                    d.members.rows = rows.clone();
                    d.members.revision += 1;
                    d.members.has_more = false;
                    cx.notify();
                }
                save_json(file_name, rows, cx);
            }
            Err(e) => {
                d.members.exporting = false;
                let message = user_facing_error(&e, &t("dialog.group.members.failed_to_load", cx));
                toast(ToastKind::Error, message, cx);
            }
        },
    );
}

/// `saveJsonFile`: the platform's save dialog, then the file.
fn save_json(file_name: String, rows: Vec<Value>, cx: &mut Context<GroupDialog>) {
    let dir = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(|home| std::path::PathBuf::from(home).join("Downloads"))
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    cx.spawn(async move |this, cx| {
        let picked = cx.update(|cx| cx.prompt_for_new_path(&dir, Some(&file_name)));
        let path = picked.await.ok().and_then(Result::ok).flatten();
        if let Some(path) = path {
            let result = serde_json::to_string_pretty(&Value::Array(rows))
                .map_err(|e| e.to_string())
                .and_then(|json| std::fs::write(&path, json).map_err(|e| e.to_string()));
            if let Err(e) = result {
                cx.update(|cx| toast(ToastKind::Error, e, cx));
            }
        }
        let _ = this.update(cx, |d, _| d.members.exporting = false);
    })
    .detach();
}

/// `members.rows` (`useGroupDialogMembers`'s `visibleRows`).
fn visible_rows(d: &GroupDialog) -> Vec<&Value> {
    let m = &d.members;
    let trimmed = m.query.trim();
    if !trimmed.is_empty() {
        if m.search_status == Status::Ready {
            let lowered = trimmed.to_lowercase();
            append_unique(
                m.search_rows.iter(),
                m.rows.iter().filter(|row| {
                    text(row.get("user"), "displayName")
                        .to_lowercase()
                        .contains(&lowered)
                }),
            )
        } else {
            m.search_rows.iter().collect()
        }
    } else if m.status == Status::Ready || !m.rows.is_empty() {
        m.rows.iter().collect()
    } else {
        d.group
            .as_ref()
            .and_then(|g| g.get("members"))
            .and_then(Value::as_array)
            .map(|a| a.iter().collect())
            .unwrap_or_default()
    }
}

// ------------------------------------------------------------ Drawing

/// A small bordered pill: `Badge variant="outline"` (`h-4 px-1.5 text-[10px]`
/// for role chips, `h-5 px-2 text-xs` for counts).
fn pill(text: impl Into<SharedString>, height: f32, pad: f32, size: f32, p: &Palette) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(height))
        .px(px(pad))
        .rounded_full()
        .border_1()
        .border_color(p.get("border"))
        .text_size(px(size))
        .line_height(px(height - 2.))
        .text_color(p.get("muted-foreground"))
        .child(text.into())
}

// ------------------------------------------------------------ Windowing

/// `slot`'s value for `key`, built again only when the key changes.
pub(crate) fn cached<K: PartialEq, V>(
    slot: &mut Option<(K, Rc<V>)>,
    key: K,
    build: impl FnOnce(&K) -> V,
) -> Rc<V> {
    match slot {
        Some((old, value)) if *old == key => value.clone(),
        _ => {
            let value = Rc::new(build(&key));
            *slot = Some((key, value.clone()));
            value
        }
    }
}

/// The items in row `row` of `len` items, `columns` to a row.
fn row_items(row: usize, columns: usize, len: usize) -> Range<usize> {
    let start = (row * columns).min(len);
    start..(start + columns).min(len)
}

/// The height of rows `heights` tall with `gap` between them.
fn total_height(heights: &[f32], gap: f32) -> f32 {
    heights.iter().sum::<f32>() + gap * heights.len().saturating_sub(1) as f32
}

/// Calls `draw(row, top)` for each row that reaches into `lo..=hi` (measured
/// from the first row's top). `draw` returns the row's real height, which
/// replaces the one in `heights`; true when any differed.
fn walk_rows(
    heights: &mut [f32],
    gap: f32,
    lo: f32,
    hi: f32,
    mut draw: impl FnMut(usize, f32) -> f32,
) -> bool {
    let mut top = 0.;
    let mut changed = false;
    for (row, height) in heights.iter_mut().enumerate() {
        if top > hi {
            break;
        }
        if top + *height >= lo {
            let measured = draw(row, top);
            if (measured - *height).abs() > 0.5 {
                *height = measured;
                changed = true;
            }
        }
        top += *height + gap;
    }
    changed
}

/// A [`windowed_grid`]'s memory between frames.
#[derive(Default)]
struct GridState {
    /// The measured width, in CSS pixels.
    width: f32,
    /// The columns, width and zoom `heights` were measured at.
    measured_at: (u16, u32, u32),
    /// Each row's height as drawn, else the estimate.
    heights: Vec<f32>,
}

type Cells = Box<dyn Fn(usize, &mut Window, &mut App) -> AnyElement>;

struct WindowedGrid {
    state: Entity<GridState>,
    len: usize,
    columns: u16,
    gap: f32,
    unsettled: Rc<Cell<bool>>,
    cell: Cells,
}

/// `grid-cols-[repeat(auto-fill,minmax(11rem,1fr))] items-start gap-1` of
/// `len` cells inside a shared scroll area: the full height is laid out, and
/// only the rows near the clip are built. `unsettled` is set when a row or
/// the width turned out other than laid out; another frame follows.
pub(crate) fn windowed_grid(
    key: impl Into<ElementId>,
    len: usize,
    unsettled: Rc<Cell<bool>>,
    cell: impl Fn(usize, &mut Window, &mut App) -> AnyElement + 'static,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let state = window.use_keyed_state(key, cx, |_, _| GridState::default());
    let columns = state.update(cx, |s, _| {
        let columns = auto_fill_columns(s.width, TILE_MIN_WIDTH, TILE_GAP);
        let measured_at = (columns, s.width.to_bits(), zoom().to_bits());
        if s.measured_at != measured_at {
            s.measured_at = measured_at;
            s.heights.clear();
        }
        s.heights.resize(
            len.div_ceil(usize::from(columns)),
            f32::from(px(TILE_ROW_ESTIMATE)),
        );
        columns
    });
    WindowedGrid {
        state,
        len,
        columns,
        gap: TILE_GAP,
        unsettled,
        cell: Box::new(cell),
    }
    .into_any_element()
}

/// [`windowed_grid`] with one full-width column and no gap: `len` rows of
/// about `height`, built only near the clip.
pub(crate) fn windowed_rows(
    key: impl Into<ElementId>,
    len: usize,
    height: f32,
    row: impl Fn(usize, &mut Window, &mut App) -> AnyElement + 'static,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let state = window.use_keyed_state(key, cx, |_, _| GridState::default());
    state.update(cx, |s, _| {
        let measured_at = (1, s.width.to_bits(), zoom().to_bits());
        if s.measured_at != measured_at {
            s.measured_at = measured_at;
            s.heights.clear();
        }
        s.heights.resize(len, f32::from(px(height)));
    });
    WindowedGrid {
        state,
        len,
        columns: 1,
        gap: 0.,
        unsettled: Rc::default(),
        cell: Box::new(row),
    }
    .into_any_element()
}

impl Element for WindowedGrid {
    type RequestLayoutState = ();
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let height = total_height(&self.state.read(cx).heights, f32::from(px(self.gap)));
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = gpui::px(height).into();
        style.flex_shrink = 0.;
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let clip = window.content_mask().bounds;
        let overscan = f32::from(px(OVERSCAN));
        let lo = f32::from(clip.top() - bounds.top()) - overscan;
        let hi = f32::from(clip.bottom() - bounds.top()) + overscan;
        let width = css(bounds.size.width);
        let (mut heights, resized) = self.state.update(cx, |s, _| {
            let resized = (s.width - width).abs() > 0.5;
            if resized {
                s.width = width;
            }
            (std::mem::take(&mut s.heights), resized)
        });
        let mut drawn = Vec::new();
        let gap = f32::from(px(self.gap));
        let changed = walk_rows(&mut heights, gap, lo, hi, |row, top| {
            let mut cells = Vec::new();
            for index in row_items(row, usize::from(self.columns), self.len) {
                cells.push(div().min_w_0().child((self.cell)(index, window, cx)));
            }
            let mut el = div()
                .w(bounds.size.width)
                .grid()
                .grid_cols(self.columns)
                .items_start()
                .gap(px(self.gap))
                .children(cells)
                .into_any_element();
            let available = size(
                AvailableSpace::Definite(bounds.size.width),
                AvailableSpace::MinContent,
            );
            let measured = el.layout_as_root(available, window, cx);
            el.prepaint_at(
                point(bounds.left(), bounds.top() + gpui::px(top)),
                window,
                cx,
            );
            drawn.push(el);
            f32::from(measured.height)
        });
        self.state.update(cx, |s, _| s.heights = heights);
        if changed || resized {
            self.unsettled.set(true);
            let state = self.state.clone();
            cx.defer(move |cx| state.update(cx, |_, cx| cx.notify()));
        }
        drawn
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        drawn: &mut Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for row in drawn {
            row.paint(window, cx);
        }
    }
}

// ------------------------------------------------------------ View rows

/// What a [`tile`] shows of a member row.
struct MemberTile {
    label: String,
    image: String,
    user_id: String,
    /// `user.displayName`, the dialog's title on open.
    title: String,
    role_ids: Vec<String>,
    visibility: String,
    representing: bool,
    is_friend: bool,
}

impl MemberTile {
    fn new(row: &Value, is_friend: bool, endpoint: &str) -> Self {
        let user = row.get("user").filter(|u| u.is_object());
        Self {
            label: row_label(row),
            image: row_image(row, endpoint),
            user_id: member_user_id(row).to_string(),
            title: text(user, "displayName").to_string(),
            role_ids: strings(row.get("roleIds"))
                .into_iter()
                .map(str::to_string)
                .collect(),
            visibility: text(Some(row), "visibility").to_string(),
            representing: row
                .get("isRepresenting")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            is_friend,
        }
    }
}

/// A role section's rows (a [`Bucket`], owned).
struct Section {
    key: String,
    title: String,
    role_id: Option<String>,
    rows: Rc<Vec<MemberTile>>,
}

/// Everything [`ViewData`] is built from.
#[derive(PartialEq)]
struct ViewKey {
    /// `MembersState::revision`.
    revision: u64,
    /// The session's, for who is a friend.
    roster_revision: u64,
    query: String,
    search_status: Status,
    status: Status,
    friends_only: bool,
    endpoint: String,
    /// The group's ranked roles and their labels.
    roles: Rc<Vec<(Role, String)>>,
    everyone: String,
    /// The group's own `members`, while they stand in for the pages.
    fallback: Option<Value>,
}

/// The rows as drawn: the search results, or the role sections.
#[derive(Default)]
struct ViewData {
    search: Rc<Vec<MemberTile>>,
    /// Staff and member rows together are none (before the friend filter).
    pool_empty: bool,
    sections: Vec<Section>,
}

fn view_data(d: &GroupDialog, key: &ViewKey, cx: &App) -> ViewData {
    let friends = &d.session.read(cx).roster.friends;
    let is_friend = |row: &Value| friends.contains_key(member_user_id(row));
    let member = |row: &Value| MemberTile::new(row, is_friend(row), &key.endpoint);
    let model_rows = visible_rows(d);
    if !key.query.is_empty() {
        return ViewData {
            search: Rc::new(model_rows.into_iter().map(member).collect()),
            ..Default::default()
        };
    }
    let mut pool = append_unique(d.members.staff_rows.iter(), model_rows);
    let pool_empty = pool.is_empty();
    if key.friends_only {
        pool.retain(|row| is_friend(row));
    }
    let sections = bucket_rows(&pool, &key.roles, &key.everyone)
        .into_iter()
        .map(|b| Section {
            key: b.key,
            title: b.title,
            role_id: b.role_id,
            rows: Rc::new(b.rows.into_iter().map(member).collect()),
        })
        .collect();
    ViewData {
        search: Rc::default(),
        pool_empty,
        sections,
    }
}

/// `toggled`'s `<viewMode>:<bucket key>`.
fn scoped_key(friends_only: bool, key: &str) -> String {
    format!("{}:{key}", if friends_only { "friends" } else { "all" })
}

/// `GroupMemberTile`.
fn tile(
    index: usize,
    row: &MemberTile,
    roles: &[(Role, String)],
    omit_role: Option<&str>,
    p: &Palette,
    cx: &App,
) -> AnyElement {
    let user_id = row.user_id.clone();
    let notable: Vec<&str> = roles
        .iter()
        .filter(|(role, _)| Some(role.id.as_str()) != omit_role && row.role_ids.contains(&role.id))
        .map(|(_, label)| label.as_str())
        .collect();
    let visible = &notable[..notable.len().min(ROLE_CHIP_LIMIT)];
    let hidden = &notable[notable.len().min(ROLE_CHIP_LIMIT)..];
    let visibility = row.visibility.as_str();
    let representing = row.representing;
    let hidden_membership = row.is_friend && !visibility.is_empty() && visibility != "visible";
    let muted = p.get("muted-foreground");

    let mut item = UserListItem::new(("group-member-tile", index), row.label.clone())
        .image(row.image.clone())
        .user_id(user_id.clone())
        .disabled(false);
    if representing || hidden_membership {
        let mut suffix = div().flex().flex_none().items_center().gap(px(4.));
        if representing {
            suffix = suffix.child(
                Tooltip::new(
                    ("group-member-rep", index),
                    div().flex().flex_none().child(icon("tag", 14., muted)),
                    t("dialog.group.members.representing", cx),
                )
                .intent(),
            );
        }
        if hidden_membership {
            let (name, key) = if visibility == "friends" {
                ("users", "dialog.user.label.visibility_friends")
            } else {
                ("eye-off", "dialog.user.label.visibility_hidden")
            };
            suffix = suffix.child(
                Tooltip::new(
                    ("group-member-vis", index),
                    div().flex().flex_none().child(icon(name, 14., muted)),
                    t(key, cx),
                )
                .intent(),
            );
        }
        item = item.suffix(suffix);
    }
    if !visible.is_empty() {
        let mut chips = div()
            .mt(px(2.))
            .flex()
            .flex_wrap()
            .min_w_0()
            .items_center()
            .gap(px(4.));
        for name in visible {
            chips = chips.child(
                pill(name.to_string(), 16., 6., 10., p)
                    .max_w_full()
                    .truncate(),
            );
        }
        if !hidden.is_empty() {
            chips = chips.child(
                Tooltip::new(
                    ("group-member-more-roles", index),
                    pill(format!("+{}", hidden.len()), 16., 6., 10., p),
                    hidden.join(", "),
                )
                .intent(),
            );
        }
        item = item.subline(chips);
    }
    let title = row.title.clone();
    item.on_open(move |_, window, cx| {
        if !user_id.is_empty() {
            open_user((user_id.clone(), title.clone()), window, cx);
        }
    })
    .into_any_element()
}

/// `GroupListState`.
fn list_state(loading: bool, error: &str, p: &Palette, cx: &App) -> AnyElement {
    if loading {
        return div()
            .flex()
            .min_h(px(128.))
            .items_center()
            .justify_center()
            .gap(px(8.))
            .text_size(px(14.))
            .text_color(p.get("muted-foreground"))
            .child(spinner_sized(
                "group-members-loading",
                16.,
                p.get("foreground"),
            ))
            .child(t("dialog.group.loading.loading", cx))
            .into_any_element();
    }
    if !error.is_empty() {
        return div()
            .px(px(10.))
            .py(px(8.))
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.get("card"))
            .text_size(px(14.))
            .text_color(p.get("destructive/90"))
            .child(error.to_string())
            .into_any_element();
    }
    Empty::new(t("dialog.group.members.header", cx))
        .description(t("common.no_matching_entries", cx))
        .bordered()
        .min_h(px(128.))
        .into_any_element()
}

/// `GroupMembersPanel`.
pub(super) fn members_tab(
    d: &mut GroupDialog,
    this: &Entity<GroupDialog>,
    window: &mut Window,
    cx: &mut Context<GroupDialog>,
) -> AnyElement {
    ensure_started(d, window, cx);
    let p = theme(cx).palette().clone();

    // The rows, built again only when what they show changes.
    let (endpoint, roster_revision) = {
        let session = d.session.read(cx);
        (session.endpoint.clone(), session.roster_revision)
    };
    let roles: Vec<(Role, String)> = ranked_roles(d.group.as_ref())
        .into_iter()
        .map(|r| {
            let label = role_label(&r.name, cx);
            (r, label)
        })
        .collect();
    let m = &d.members;
    let paged = !m.query.trim().is_empty() || m.status == Status::Ready || !m.rows.is_empty();
    let key = ViewKey {
        revision: m.revision,
        roster_revision,
        query: m.query.trim().to_string(),
        search_status: m.search_status,
        status: m.status,
        friends_only: m.friends_only,
        endpoint,
        roles: Rc::new(roles),
        everyone: role_label("Everyone", cx),
        fallback: d
            .group
            .as_ref()
            .filter(|_| !paged)
            .and_then(|g| g.get("members"))
            .cloned(),
    };
    let roles = key.roles.clone();
    let mut slot = d.members.view.take();
    let data = cached(&mut slot, key, |key| view_data(d, key, cx));
    d.members.view = slot;

    let m = &d.members;
    let group = d.group.as_ref();
    let member_loaded = m.rows.len();
    let total = group
        .and_then(|g| g.get("memberCount"))
        .and_then(Value::as_f64)
        .map(|n| n.max(0.) as usize);
    let member_total = total.unwrap_or(member_loaded);
    let searching = !m.query.trim().is_empty();
    let has_more = !searching && m.has_more;
    let members_busy = m.status == Status::Running;
    let model_error = if m.error.is_empty() {
        m.search_error.clone()
    } else {
        m.error.clone()
    };
    let ranked_count: usize = data
        .sections
        .iter()
        .filter(|b| b.role_id.is_some())
        .map(|b| b.rows.len())
        .sum();
    let base_loaded = data.sections.last().map(|b| b.rows.len()).unwrap_or(0);
    let base_count = if m.friends_only {
        base_loaded
    } else {
        member_total.saturating_sub(ranked_count).max(base_loaded)
    };
    let friends_only = m.friends_only;
    let is_open = |toggled: &HashSet<String>, key: &str, count: usize| {
        toggled.contains(&scoped_key(friends_only, key)) == (count > AUTO_COLLAPSE_COUNT)
    };
    let buckets: Vec<&Section> = data
        .sections
        .iter()
        .filter(|b| {
            if b.role_id.is_some() {
                !b.rows.is_empty()
            } else {
                base_count > 0
            }
        })
        .collect();
    let auto_load = has_more
        && model_error.is_empty()
        && (friends_only || is_open(&m.toggled, BASE_BUCKET_KEY, base_count));

    let list_busy = if searching {
        m.search_status == Status::Running && data.search.is_empty()
    } else {
        members_busy && data.pool_empty
    };
    let list_error = !model_error.is_empty() && (searching || member_loaded == 0);
    let list_empty = !searching && !has_more && buckets.is_empty();
    let unsettled: Rc<Cell<bool>> = Rc::default();
    let palette = Rc::new(p.clone());

    // The toolbar.
    let view_labels = [
        t("dialog.group.members.view_all", cx),
        t("dialog.group.members.friends", cx),
    ];
    let on_view = this.clone();
    let on_clear = this.clone();
    let on_refresh = this.clone();
    let export_loaded = this.clone();
    let export_all = this.clone();
    let menu = {
        let mut menu = toolbar_overflow_menu("group-members-more", cx).entry(
            MenuItem::new(t_with(
                "dialog.group.members.export_loaded",
                &[("count", member_loaded.to_string())],
                cx,
            ))
            .icon("download")
            .disabled(member_loaded == 0)
            .on_select(move |_, cx| {
                export_loaded.update(cx, |d, cx| export(d, false, cx));
            }),
        );
        if has_more {
            menu = menu.entry(
                MenuItem::new(t_with(
                    "dialog.group.members.export_all",
                    &[("count", member_total.to_string())],
                    cx,
                ))
                .icon("download")
                .on_select(move |_, cx| {
                    export_all.update(cx, |d, cx| export(d, true, cx));
                }),
            );
        }
        menu
    };
    let mut search = ToolbarSearch::new("group-members-search", m.search.as_ref().unwrap())
        .width(256.)
        .on_clear(move |_, cx| {
            on_clear.update(cx, |d, cx| set_query(d, String::new(), cx));
        });
    search = search.disabled(false);
    let toolbar = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .child(search)
        .child(
            ToggleGroup::new("group-members-view", view_labels)
                .separators()
                .selected(Some(usize::from(friends_only)))
                .disabled_items([searching, searching])
                .on_select(move |index, _, cx| {
                    on_view.update(cx, |d, cx| {
                        d.members.friends_only = index == 1;
                        cx.notify();
                    });
                }),
        )
        .child(
            div()
                .ml_auto()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(toolbar_refresh_button(
                    "group-members-refresh",
                    members_busy,
                    false,
                    move |_, cx| {
                        on_refresh.update(cx, refresh);
                    },
                    cx,
                ))
                .child(menu),
        );

    // The body.
    let body: Option<AnyElement> = if list_busy || list_error {
        Some(list_state(list_busy, &model_error, &p, cx))
    } else if searching {
        if !data.search.is_empty() {
            let (rows, roles, p_cell) = (data.search.clone(), roles.clone(), palette.clone());
            let results = windowed_grid(
                "group-members-search-grid",
                rows.len(),
                unsettled.clone(),
                move |i, _, cx| tile(i, &rows[i], &roles, None, &p_cell, cx),
                window,
                cx,
            );
            let count = t_with(
                "dialog.group.members.search_results",
                &[("count", data.search.len().to_string())],
                cx,
            );
            let footer = div()
                .px(px(4.))
                .text_size(px(12.))
                .text_color(p.get("muted-foreground"))
                .child(count);
            Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(results)
                    .child(footer)
                    .into_any_element(),
            )
        } else if m.search_status == Status::Ready {
            Some(list_state(false, "", &p, cx))
        } else {
            None
        }
    } else if list_empty {
        Some(list_state(false, "", &p, cx))
    } else {
        let mut sections = div().flex().flex_col().gap(px(4.));
        let mut tile_offset = 0usize;
        for (index, bucket) in buckets.iter().enumerate() {
            let count = if bucket.role_id.is_some() {
                bucket.rows.len()
            } else {
                base_count
            };
            let open = is_open(&m.toggled, &bucket.key, count);
            let scoped = scoped_key(friends_only, &bucket.key);
            let on_toggle = this.clone();
            let header = div()
                .id(("group-members-bucket", index))
                .flex()
                .items_center()
                .gap(px(8.))
                .w_full()
                .h(px(32.))
                .px(px(10.))
                .rounded(radius_lg())
                .cursor_pointer()
                .text_size(px(14.))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(p.get("foreground"))
                .hover(|el| el.bg(p.get("accent")))
                .on_click(move |_, _, cx| {
                    let scoped = scoped.clone();
                    on_toggle.update(cx, |d, cx| {
                        if !d.members.toggled.remove(&scoped) {
                            d.members.toggled.insert(scoped);
                        }
                        cx.notify();
                    });
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(bucket.title.clone()),
                )
                .child(pill(count.to_string(), 20., 8., 12., &p))
                .child(icon(
                    if open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    16.,
                    p.get("foreground"),
                ));
            let mut section = div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .when(index > 0, |el| el.pt(px(8.)))
                .child(header);
            if open {
                let (rows, roles, p_cell) = (bucket.rows.clone(), roles.clone(), palette.clone());
                let omit = bucket.role_id.clone();
                // Tile ids run on across the open sections.
                let first = tile_offset + 1;
                tile_offset += rows.len();
                section = section.child(windowed_grid(
                    SharedString::from(format!("group-members-grid-{}", bucket.key)),
                    rows.len(),
                    unsettled.clone(),
                    move |i, _, cx| tile(first + i, &rows[i], &roles, omit.as_deref(), &p_cell, cx),
                    window,
                    cx,
                ));
            }
            sections = sections.child(section);
        }
        if has_more || member_loaded > 0 {
            let on_more = this.clone();
            let sentinel = this.clone();
            let mut footer = div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(12.))
                .px(px(4.))
                .py(px(4.))
                .text_size(px(12.))
                .text_color(p.get("muted-foreground"))
                .child(div().child(t_with(
                    "dialog.group.members.loaded_of_total",
                    &[
                        ("loaded", member_loaded.to_string()),
                        ("total", member_total.to_string()),
                    ],
                    cx,
                )));
            if !model_error.is_empty() {
                footer = footer.child(div().text_color(p.get("destructive")).child(model_error));
            }
            if has_more {
                footer = footer.child(
                    Button::new("group-members-load-more", t("common.load_more", cx))
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .disabled(m.loading_more)
                        .on_click(move |_, _, cx| {
                            on_more.update(cx, load_more);
                        }),
                );
            }
            if auto_load {
                // The `IntersectionObserver` on the footer: load the next
                // page whenever it is inside the scroll area's clip.
                footer = footer.child(
                    canvas(
                        move |bounds, window, cx| {
                            // Not while the grids above are still
                            // settling on their heights.
                            if !unsettled.get() && window.content_mask().bounds.intersects(&bounds)
                            {
                                let sentinel = sentinel;
                                cx.defer(move |cx| {
                                    sentinel.update(cx, load_more);
                                });
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                );
            }
            sections = sections.child(footer);
        }
        Some(sections.into_any_element())
    };

    entity_dialog_tab_content("group-dialog-members", window, cx)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(toolbar)
                .children(body),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(heights: &mut [f32], lo: f32, hi: f32) -> Vec<(usize, f32)> {
        let mut rows = Vec::new();
        let measured = heights.to_vec();
        walk_rows(heights, 4., lo, hi, |row, top| {
            rows.push((row, top));
            measured[row]
        });
        rows
    }

    #[test]
    fn a_reload_reads_the_pages_loaded_so_far() {
        assert_eq!(pages_loaded(0), 1);
        assert_eq!(pages_loaded(PAGE_SIZE), 1);
        assert_eq!(pages_loaded(PAGE_SIZE + 1), 2);
        assert_eq!(pages_loaded(usize::MAX / 2), MAX_PAGES);
    }

    #[test]
    fn an_empty_grid_draws_nothing() {
        assert_eq!(total_height(&[], 4.), 0.);
        assert!(drawn(&mut [], -100., 100.).is_empty());
    }

    #[test]
    fn only_the_rows_reaching_into_the_window_are_drawn() {
        // Ten 50px rows, 4px apart: row n starts at 54n.
        let mut h = [50.; 10];
        assert_eq!(total_height(&h, 4.), 536.);
        // First.
        assert_eq!(drawn(&mut h, -400., 60.), vec![(0, 0.), (1, 54.)]);
        // Middle, both ends partly visible.
        assert_eq!(
            drawn(&mut h, 150., 220.),
            vec![(2, 108.), (3, 162.), (4, 216.)]
        );
        // Last.
        assert_eq!(drawn(&mut h, 500., 900.), vec![(9, 486.)]);
        // Wholly above or below the grid.
        assert!(drawn(&mut h, -900., -100.).is_empty());
        assert!(drawn(&mut h, 600., 900.).is_empty());
    }

    #[test]
    fn a_drawn_row_takes_its_real_height() {
        let mut h = [50.; 3];
        let mut tops = Vec::new();
        let changed = walk_rows(&mut h, 4., 0., 1000., |row, top| {
            tops.push(top);
            if row == 0 {
                70.
            } else {
                50.
            }
        });
        assert!(changed);
        assert_eq!(h, [70., 50., 50.]);
        assert_eq!(tops, vec![0., 74., 128.]);
    }

    #[test]
    fn rows_hold_their_items() {
        assert_eq!(row_items(0, 3, 7), 0..3);
        assert_eq!(row_items(2, 3, 7), 6..7);
        assert_eq!(row_items(0, 3, 0), 0..0);
    }

    #[test]
    fn the_cache_builds_again_only_for_a_new_key() {
        let mut slot = None;
        let first = cached(&mut slot, (1, "a"), |_| 10);
        let same = cached(&mut slot, (1, "a"), |_| 20);
        assert!(Rc::ptr_eq(&first, &same));
        assert_eq!(*cached(&mut slot, (2, "a"), |_| 30), 30);
        assert_eq!(*cached(&mut slot, (2, "b"), |_| 40), 40);
    }
}

/// The grid drawn in a window, in a scroll area as the tabs have it.
#[cfg(test)]
mod grid_tests {
    use std::cell::RefCell;
    use std::collections::BTreeSet;

    use gpui::{Render, ScrollDelta, ScrollEvent, ScrollHandle, TestAppContext, VisualTestContext};

    use super::*;

    const LEN: usize = 3000;

    struct Page {
        scroll: ScrollHandle,
        drawn: Rc<RefCell<BTreeSet<usize>>>,
        renders: usize,
    }

    impl Render for Page {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.renders += 1;
            // A grid that never settles would draw for ever.
            assert!(self.renders < 60, "the grid keeps drawing");
            let drawn = self.drawn.clone();
            let grid = windowed_grid(
                "grid",
                LEN,
                Rc::default(),
                move |i, _, _| {
                    drawn.borrow_mut().insert(i);
                    // Some tiles are taller than the estimate.
                    div()
                        .h(px(if i % 7 == 0 { 80. } else { 54. }))
                        .into_any_element()
                },
                window,
                cx,
            );
            div()
                .id("scroll")
                .w(gpui::px(600.))
                .h(gpui::px(400.))
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(div().flex().flex_col().child(grid))
        }
    }

    fn frame(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }

    #[gpui::test]
    fn only_tiles_near_the_viewport_are_drawn_and_it_settles(cx: &mut TestAppContext) {
        cx.update(|cx| {
            vrcx_0_native_kit::init(vrcx_0_native_kit::theme::Mode::Dark, cx);
        });
        let drawn: Rc<RefCell<BTreeSet<usize>>> = Rc::default();
        let (scroll, seen) = (ScrollHandle::new(), drawn.clone());
        let handle = scroll.clone();
        let (_, cx) = cx.add_window_view(move |_, _| Page {
            scroll,
            drawn: seen,
            renders: 0,
        });
        for _ in 0..3 {
            frame(cx);
        }
        drawn.borrow_mut().clear();
        frame(cx);
        let top = drawn.borrow().clone();
        assert!(top.contains(&0));
        assert!(top.len() < 100, "{} tiles drawn", top.len());

        cx.simulate_event(ScrollEvent {
            position: point(gpui::px(100.), gpui::px(100.)),
            delta: ScrollDelta::Pixels(point(gpui::px(0.), gpui::px(-20_000.))),
            ..Default::default()
        });
        for _ in 0..3 {
            frame(cx);
        }
        assert!(handle.offset().y < gpui::px(-10_000.));
        drawn.borrow_mut().clear();
        frame(cx);
        let middle = drawn.borrow().clone();
        assert!(!middle.is_empty() && middle.len() < 100);
        assert!(middle.is_disjoint(&top));
        // Whole rows, with none missing between them.
        let (first, last) = (*middle.first().unwrap(), *middle.last().unwrap());
        assert_eq!(middle.len(), last - first + 1);
    }
}
