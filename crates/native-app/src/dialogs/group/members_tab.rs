//! The group dialog's Members tab: `GroupMembersPanel` (`GroupMembersPanel.tsx`:
//! the search box, the All / Friends toggle, refresh, the export menu, the
//! role sections of `bucketRows` with their `MemberTileGrid` of
//! `GroupMemberTile`s, the search results and the load-more footer) with
//! `GroupListState`, over `useGroupDialogMembers` (`useGroupMemberPages`,
//! the staff-role pages, the debounced search) and `useFriendMemberIds`.
//!
//! Export (`exportMembers`) writes the rows to a JSON file picked with the
//! platform's save dialog. The web's `IntersectionObserver` on the footer
//! is a check of the footer's bounds against the scroll area's clip in
//! prepaint.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui::{
    canvas, div, prelude::*, AnyElement, App, Context, ElementId, Entity, SharedString,
    Subscription, Window,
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
use vrcx_0_native_kit::scale::{css, px};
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
fn bucket_rows<'a>(rows: &[&'a Value], roles: &[(Role, String)], cx: &App) -> Vec<Bucket<'a>> {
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
        title: role_label("Everyone", cx),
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
                    m.status = Status::Ready;
                }
                Err(e) => {
                    m.rows.clear();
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

/// `loadStaff`: the first page of each staff role (up to four).
fn load_staff(d: &mut GroupDialog, cx: &mut Context<GroupDialog>) {
    d.members.staff_request += 1;
    let request = d.members.staff_request;
    let ids: Vec<String> = staff_role_ids(d.group.as_ref())
        .into_iter()
        .take(STAFF_ROLE_FETCH_LIMIT)
        .collect();
    if ids.is_empty() {
        d.members.staff_rows.clear();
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
                if m.staff_pending == 0 {
                    let mut merged: Vec<Value> = Vec::new();
                    for part in m.staff_parts.iter().flatten() {
                        merged = owned_unique(&merged, part.clone());
                    }
                    m.staff_rows = merged;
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
    if !std::mem::take(&mut d.members.roles_changed) || !d.members.started {
        return;
    }
    refresh(d, cx);
    let query = std::mem::take(&mut d.members.query);
    set_query(d, query, cx);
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
                            m.search_status = Status::Ready;
                            m.search_error.clear();
                        }
                        Err(e) => {
                            m.search_rows.clear();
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

/// `MemberTileGrid`'s `grid-cols-[repeat(auto-fill,minmax(11rem,1fr))] gap-1`.
fn grid(id: ElementId, items: Vec<AnyElement>, window: &mut Window, cx: &mut App) -> AnyElement {
    let width = window.use_keyed_state((id.clone(), "width"), cx, |_, _| 0f32);
    let columns = auto_fill_columns(*width.read(cx), 176., 4.);
    let measure = canvas(
        move |bounds, _, cx| {
            let w = css(bounds.size.width);
            if (w - *width.read(cx)).abs() > 0.5 {
                width.update(cx, |v, cx| {
                    *v = w;
                    cx.notify();
                });
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full();
    div()
        .id(id)
        .relative()
        .min_w_0()
        .child(
            div()
                .grid()
                .grid_cols(columns)
                .items_start()
                .gap(px(4.))
                .children(items.into_iter().map(|item| div().min_w_0().child(item))),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top_0()
                .bottom_0()
                .child(measure),
        )
        .into_any_element()
}

/// `toggled`'s `<viewMode>:<bucket key>`.
fn scoped_key(friends_only: bool, key: &str) -> String {
    format!("{}:{key}", if friends_only { "friends" } else { "all" })
}

/// `GroupMemberTile`.
#[allow(clippy::too_many_arguments)]
fn tile(
    index: usize,
    row: &Value,
    roles: &[(Role, String)],
    omit_role: Option<&str>,
    is_friend: bool,
    endpoint: &str,
    p: &Palette,
    cx: &App,
) -> AnyElement {
    let label = row_label(row);
    let image = row_image(row, endpoint);
    let user = row.get("user").filter(|u| u.is_object());
    let user_id = member_user_id(row).to_string();
    let row_roles = strings(row.get("roleIds"));
    let notable: Vec<&str> = roles
        .iter()
        .filter(|(role, _)| {
            Some(role.id.as_str()) != omit_role && row_roles.contains(&role.id.as_str())
        })
        .map(|(_, label)| label.as_str())
        .collect();
    let visible = &notable[..notable.len().min(ROLE_CHIP_LIMIT)];
    let hidden = &notable[notable.len().min(ROLE_CHIP_LIMIT)..];
    let visibility = text(Some(row), "visibility");
    let representing = row
        .get("isRepresenting")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let hidden_membership = is_friend && !visibility.is_empty() && visibility != "visible";
    let muted = p.get("muted-foreground");

    let mut item = UserListItem::new(("group-member-tile", index), label)
        .image(image)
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
    let title = text(user, "displayName").to_string();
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

    // The roster: `useFriendMemberIds`, and the image endpoint.
    let (endpoint, friend_ids): (String, HashSet<String>) = {
        let session = d.session.read(cx);
        let ids = d
            .members
            .staff_rows
            .iter()
            .chain(d.members.rows.iter())
            .chain(d.members.search_rows.iter())
            .map(|r| member_user_id(r).to_string())
            .filter(|id| session.roster.friends.contains_key(id))
            .collect();
        (session.endpoint.clone(), ids)
    };
    let is_friend = |row: &Value| friend_ids.contains(member_user_id(row));

    let m = &d.members;
    let group = d.group.as_ref();
    let roles: Vec<(Role, String)> = ranked_roles(group)
        .into_iter()
        .map(|r| {
            let label = role_label(&r.name, cx);
            (r, label)
        })
        .collect();
    let member_loaded = m.rows.len();
    let total = group
        .and_then(|g| g.get("memberCount"))
        .and_then(Value::as_f64)
        .map(|n| n.max(0.) as usize);
    let member_total = total.unwrap_or(member_loaded);
    let searching = !m.query.trim().is_empty();
    let model_rows = visible_rows(d);
    let has_more = !searching && m.has_more;
    let members_busy = m.status == Status::Running;
    let model_error = if m.error.is_empty() {
        m.search_error.clone()
    } else {
        m.error.clone()
    };
    let pool = append_unique(m.staff_rows.iter(), model_rows.iter().copied());
    let visible_pool: Vec<&Value> = if m.friends_only {
        pool.iter().copied().filter(|r| is_friend(r)).collect()
    } else {
        pool.clone()
    };
    let all_buckets = bucket_rows(&visible_pool, &roles, cx);
    let ranked_count: usize = all_buckets
        .iter()
        .filter(|b| b.role_id.is_some())
        .map(|b| b.rows.len())
        .sum();
    let base_loaded = all_buckets.last().map(|b| b.rows.len()).unwrap_or(0);
    let base_count = if m.friends_only {
        base_loaded
    } else {
        member_total.saturating_sub(ranked_count).max(base_loaded)
    };
    let friends_only = m.friends_only;
    let is_open = |toggled: &HashSet<String>, key: &str, count: usize| {
        toggled.contains(&scoped_key(friends_only, key)) == (count > AUTO_COLLAPSE_COUNT)
    };
    let buckets: Vec<Bucket> = all_buckets
        .into_iter()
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
        m.search_status == Status::Running && model_rows.is_empty()
    } else {
        members_busy && pool.is_empty()
    };
    let list_error = !model_error.is_empty() && (searching || member_loaded == 0);
    let list_empty = !searching && !has_more && buckets.is_empty();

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
        if !model_rows.is_empty() {
            let items: Vec<AnyElement> = model_rows
                .iter()
                .enumerate()
                .map(|(i, row)| tile(i, row, &roles, None, is_friend(row), &endpoint, &p, cx))
                .collect();
            let count = t_with(
                "dialog.group.members.search_results",
                &[("count", model_rows.len().to_string())],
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
                    .child(grid(
                        ElementId::from("group-members-search-grid"),
                        items,
                        window,
                        cx,
                    ))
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
        let mut tile_index = 0usize;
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
                let items: Vec<AnyElement> = bucket
                    .rows
                    .iter()
                    .map(|row| {
                        tile_index += 1;
                        tile(
                            tile_index,
                            row,
                            &roles,
                            bucket.role_id.as_deref(),
                            is_friend(row),
                            &endpoint,
                            &p,
                            cx,
                        )
                    })
                    .collect();
                section = section.child(grid(
                    ElementId::from(("group-members-grid", index)),
                    items,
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
                            if window.content_mask().bounds.intersects(&bounds) {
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
