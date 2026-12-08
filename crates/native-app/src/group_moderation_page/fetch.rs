//! The requests of the moderation page: `groupProfileRepository`'s
//! `getGroupProfile`, `getUserGroupsOverview`, member pages, `getAll*`,
//! logs and the moderation actions.

use std::sync::Arc;

use serde_json::{json, Value};
use vrcx_0_application::social::{
    VrchatGroupIdInput, VrchatGroupProfileInput, VrchatGroupUserInput,
};
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use super::perms::Tab;
use super::rows::ActionKey;
use crate::my_groups::response_json;

pub type Host = Arc<DesktopRuntimeHostState>;

/// `VRCHAT_API_DEFAULT_PAGE_SIZE`.
pub const PAGE_SIZE: usize = 100;
/// `VRCHAT_PROFILE_MAX_PAGES`.
const MAX_PAGES: usize = 50;
const FAILED: &str = "VRChat group request failed";

fn err(e: impl ToString) -> String {
    e.to_string()
}

/// `responseRows(json, key)`.
pub fn rows_of(json: &Value, key: &str) -> Vec<Value> {
    json.as_array()
        .or_else(|| json.get(key).and_then(Value::as_array))
        .cloned()
        .unwrap_or_default()
}

/// A group of `getUserGroupsOverview`.
#[derive(Clone, Debug, PartialEq)]
pub struct OverviewGroup {
    pub group_id: String,
    pub name: String,
    pub icon_url: String,
    pub member_count: Option<i64>,
    pub permissions: Vec<String>,
}

/// `getGroupProfile({ groupId })`: the group with its roles.
pub async fn fetch_profile(h: Host, group_id: String) -> Result<Value, String> {
    let response = h
        .groups()
        .get(VrchatGroupProfileInput {
            group_id,
            include_roles: true,
        })
        .await
        .map_err(err)?;
    response_json(&response, FAILED)
}

/// `getUserGroupsOverview`: the groups and whether permissions were
/// degraded.
pub async fn fetch_overview(
    h: Host,
    user_id: String,
    endpoint: String,
) -> Result<(Vec<OverviewGroup>, bool), String> {
    let input = serde_json::from_value(json!({"currentUserId": user_id, "endpoint": endpoint}))
        .map_err(err)?;
    let output = h.groups().user_groups_overview(input).await.map_err(err)?;
    let value = serde_json::to_value(&output).map_err(err)?;
    let text = |g: &Value, key: &str| {
        g.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let groups = value
        .get("groups")
        .and_then(Value::as_array)
        .map(|groups| {
            groups
                .iter()
                .map(|g| OverviewGroup {
                    group_id: text(g, "groupId"),
                    name: text(g, "name"),
                    icon_url: text(g, "iconUrl"),
                    member_count: g.get("memberCount").and_then(Value::as_i64),
                    permissions: g
                        .get("permissions")
                        .and_then(Value::as_array)
                        .map(|p| {
                            p.iter()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default();
    let degraded = value
        .get("permissionsDegraded")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Ok((groups, degraded))
}

/// `getGroupMembers` / `getGroupMembersSearch`: one page.
pub async fn fetch_member_page(
    h: Host,
    group_id: String,
    query: String,
    sort_desc: bool,
    role_id: String,
    offset: usize,
) -> Result<Vec<Value>, String> {
    if query.is_empty() {
        let input = serde_json::from_value(json!({
            "groupId": group_id,
            "n": PAGE_SIZE,
            "offset": offset,
            "sort": if sort_desc { "joinedAt:desc" } else { "joinedAt:asc" },
            "roleId": role_id,
        }))
        .map_err(err)?;
        let response = h.groups().members(input).await.map_err(err)?;
        Ok(rows_of(&response_json(&response, FAILED)?, "members"))
    } else {
        let input = serde_json::from_value(json!({
            "groupId": group_id,
            "n": PAGE_SIZE,
            "offset": offset,
            "query": query,
        }))
        .map_err(err)?;
        let response = h.groups().search_members(input).await.map_err(err)?;
        Ok(rows_of(&response_json(&response, FAILED)?, "results"))
    }
}

async fn tab_page(h: &Host, tab: Tab, group_id: &str, offset: usize) -> Result<Vec<Value>, String> {
    let paged = json!({"groupId": group_id, "n": PAGE_SIZE, "offset": offset});
    let (response, key) = match tab {
        Tab::Bans => (
            h.groups()
                .bans(serde_json::from_value(paged).map_err(err)?)
                .await,
            "bans",
        ),
        Tab::Invites => (
            h.groups()
                .invites(serde_json::from_value(paged).map_err(err)?)
                .await,
            "invites",
        ),
        Tab::Requests | Tab::Blocked => {
            let input = json!({
                "groupId": group_id,
                "n": PAGE_SIZE,
                "offset": offset,
                "blocked": tab == Tab::Blocked,
            });
            (
                h.groups()
                    .join_requests(serde_json::from_value(input).map_err(err)?)
                    .await,
                "requests",
            )
        }
        Tab::Members | Tab::Logs => return Ok(Vec::new()),
    };
    let response = response.map_err(err)?;
    Ok(rows_of(&response_json(&response, FAILED)?, key))
}

/// `getAllGroupBans` / `getAllGroupInvites` / `getAllGroupJoinRequests`
/// (`collectPages`).
pub async fn fetch_all(h: Host, tab: Tab, group_id: String) -> Result<Vec<Value>, String> {
    let mut rows = Vec::new();
    for page in 0..MAX_PAGES {
        let next = tab_page(&h, tab, &group_id, page * PAGE_SIZE).await?;
        let len = next.len();
        rows.extend(next);
        if len < PAGE_SIZE {
            break;
        }
    }
    Ok(rows)
}

/// `getGroupAuditLogTypes`.
pub async fn fetch_log_types(h: Host, group_id: String) -> Result<Vec<String>, String> {
    let response = h
        .groups()
        .audit_log_types(VrchatGroupIdInput { group_id })
        .await
        .map_err(err)?;
    let json = response_json(&response, FAILED)?;
    Ok(json
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default())
}

/// The filters of `getAllGroupLogs`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogFilters {
    pub event_types: Vec<String>,
    pub start_date: String,
    pub end_date: String,
    pub target_ids: Vec<String>,
}

/// `getAllGroupLogs`: up to 50 pages, rows deduped by id.
pub async fn fetch_logs(
    h: Host,
    group_id: String,
    filters: LogFilters,
) -> Result<Vec<Value>, String> {
    let mut rows: Vec<Value> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for page in 0..MAX_PAGES {
        let input = serde_json::from_value(json!({
            "groupId": group_id,
            "n": PAGE_SIZE,
            "offset": page * PAGE_SIZE,
            "eventTypes": filters.event_types.join(","),
            "startDate": filters.start_date,
            "endDate": filters.end_date,
            "targetIds": filters.target_ids.join(","),
        }))
        .map_err(err)?;
        let response = h.groups().logs(input).await.map_err(err)?;
        let json = response_json(&response, FAILED)?;
        for row in rows_of(&json, "results") {
            let id = row
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default()
                .to_string();
            if !id.is_empty() && !seen.insert(id) {
                continue;
            }
            rows.push(row);
        }
        if json.get("hasNext").and_then(Value::as_bool) != Some(true) {
            break;
        }
    }
    Ok(rows)
}

/// One moderation action on one user (`useGroupModerationActionController`).
pub async fn run_action(
    h: Host,
    key: ActionKey,
    group_id: String,
    user_id: String,
) -> Result<(), String> {
    let groups = h.groups();
    let user = || VrchatGroupUserInput {
        group_id: group_id.clone(),
        user_id: user_id.clone(),
    };
    let response = match key {
        ActionKey::Kick => groups.kick_member(user()).await,
        ActionKey::Ban => groups.ban_member(user()).await,
        ActionKey::Unban => groups.unban_member(user()).await,
        ActionKey::DeleteInvite => groups.delete_invite(user()).await,
        ActionKey::AcceptRequest | ActionKey::RejectRequest | ActionKey::BlockRequest => {
            let input = serde_json::from_value(json!({
                "groupId": group_id,
                "userId": user_id,
                "action": if key == ActionKey::AcceptRequest { "accept" } else { "reject" },
                "block": key == ActionKey::BlockRequest,
            }))
            .map_err(err)?;
            groups.respond_join_request(input).await
        }
        // `deleteBlockedGroupRequest` is `kickGroupMember`.
        ActionKey::DeleteBlocked => groups.kick_member(user()).await,
    }
    .map_err(err)?;
    response_json(&response, FAILED).map(|_| ())
}
