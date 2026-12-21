//! The data half of the moderation workspace: `groupModerationRows.ts`,
//! `groupModerationBatch.ts`, `groupModerationBanImport.ts`,
//! `groupModerationCsv.ts` and the pure parts of
//! `GroupModerationLogsPanel.tsx`.

use serde_json::Value;

use super::perms::{role_names, Tab};

/// `text(...values)`: the first non-blank string.
fn first_text(values: &[Option<&Value>]) -> String {
    values
        .iter()
        .filter_map(|v| v.and_then(Value::as_str))
        .find(|s| !s.trim().is_empty())
        .unwrap_or_default()
        .to_string()
}

/// A blank text reads as a dash.
fn or_dash(text: String) -> String {
    if text.is_empty() {
        "—".to_string()
    } else {
        text
    }
}

fn record(value: &Value) -> Option<&Value> {
    value.is_object().then_some(value)
}

/// `moderationRowUserId`.
pub fn row_user_id(row: &Value) -> String {
    first_text(&[
        row.get("userId"),
        row.get("targetUserId"),
        row.get("user").and_then(|u| u.get("id")),
        row.get("actorId"),
    ])
}

/// `staffRoleIdsOf` (`rankedRoles`): the ids of the management roles and
/// the roles with permissions, by their order.
pub fn staff_role_ids(group: &Value) -> Vec<String> {
    let mut roles: Vec<(f64, String)> = group
        .get("roles")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|role| {
            role.get("isManagementRole").and_then(Value::as_bool) == Some(true)
                || role
                    .get("permissions")
                    .and_then(Value::as_array)
                    .is_some_and(|p| !p.is_empty())
        })
        .filter_map(|role| {
            let id = role
                .get("id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())?;
            let order = role.get("order").and_then(Value::as_f64);
            Some((order.unwrap_or(f64::MAX), id.to_string()))
        })
        .collect();
    roles.sort_by(|a, b| a.0.total_cmp(&b.0));
    roles.into_iter().map(|(_, id)| id).collect()
}

/// `groupStaffModerators`: (id, name) of each staff member once.
pub fn staff_moderators(rows: &[Value]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for row in rows {
        let id = first_text(&[row.get("userId"), row.get("user").and_then(|u| u.get("id"))]);
        if id.is_empty() || out.iter().any(|(seen, _)| *seen == id) {
            continue;
        }
        let name = first_text(&[row.get("user").and_then(|u| u.get("displayName"))]);
        let name = if name.is_empty() { id.clone() } else { name };
        out.push((id, name));
    }
    out
}

/// `moderationRowLabel`.
pub fn row_label(row: &Value) -> String {
    if record(row).is_none() {
        return match row {
            Value::String(s) => s.clone(),
            Value::Null => "—".to_string(),
            other => other.to_string(),
        };
    }
    or_dash(first_text(&[
        row.get("user").and_then(|u| u.get("displayName")),
        row.get("displayName"),
        row.get("targetDisplayName"),
        row.get("actorDisplayName"),
        row.get("userId"),
        row.get("targetUserId"),
        row.get("actorId"),
        row.get("id"),
    ]))
}

/// `moderationRowRoleIds`.
pub fn row_role_ids(row: &Value) -> Vec<String> {
    let ids = row.get("roleIds").and_then(Value::as_array).or_else(|| {
        row.get("user")
            .and_then(|u| u.get("roleIds"))
            .and_then(Value::as_array)
    });
    ids.map(|ids| {
        ids.iter()
            .filter_map(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .collect()
    })
    .unwrap_or_default()
}

/// `moderationRowRoles`.
pub fn row_roles(row: &Value, group: &Value) -> String {
    let names = role_names(group);
    row_role_ids(row)
        .iter()
        .map(|id| {
            names
                .iter()
                .find(|(role_id, _)| role_id == id)
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| "Role".to_string())
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// `moderationRowStatus`.
pub fn row_status(row: &Value) -> String {
    or_dash(first_text(&[
        row.get("action"),
        row.get("eventType"),
        row.get("type"),
        row.get("membershipStatus"),
        row.get("visibility"),
    ]))
}

/// `GroupModerationStatusTone`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Active,
    Pending,
    Danger,
}

/// `moderationStatusTone`.
pub fn status_tone(status: &str) -> Tone {
    let value = status.to_lowercase();
    if value.is_empty() || value == "—" {
        Tone::Neutral
    } else if value.contains("banned") {
        Tone::Danger
    } else if value.contains("invited") || value.contains("request") || value.contains("pending") {
        Tone::Pending
    } else if value.contains("member") || value.contains("active") || value.contains("joined") {
        Tone::Active
    } else {
        Tone::Neutral
    }
}

/// `moderationRowDate`.
pub fn row_date(row: &Value) -> String {
    first_text(&[
        row.get("createdAt"),
        row.get("created_at"),
        row.get("updatedAt"),
        row.get("updated_at"),
        row.get("joinedAt"),
        row.get("joined_at"),
    ])
}

/// `moderationRowNote`.
pub fn row_note(row: &Value) -> String {
    [
        row.get("description"),
        row.get("note"),
        row.get("managerNotes"),
    ]
    .iter()
    .map(|v| first_text(&[*v]))
    .find(|s| !s.is_empty())
    .unwrap_or_default()
}

/// `GROUP_MODERATION_STATUS_LABEL_KEYS`.
pub fn status_label_key(status: &str) -> Option<&'static str> {
    Some(match status.trim().to_lowercase().as_str() {
        "member" => "dialog.group_member_moderation.status.member",
        "invited" => "dialog.group_member_moderation.status.invited",
        "banned" => "dialog.group_member_moderation.status.banned",
        "requested" => "dialog.group_member_moderation.status.requested",
        "blocked" => "dialog.group_member_moderation.status.blocked",
        "userblocked" => "dialog.group_member_moderation.status.userblocked",
        "joined" => "dialog.group_member_moderation.status.joined",
        "active" => "dialog.group_member_moderation.status.active",
        "pending" => "dialog.group_member_moderation.status.pending",
        _ => return None,
    })
}

/// `moderationRowSearchText`.
pub fn row_search_text(row: &Value, group: &Value) -> String {
    [
        row_label(row),
        row_user_id(row),
        row_roles(row, group),
        row_status(row),
        row_date(row),
        first_text(&[row.get("description")]),
        first_text(&[row.get("note")]),
        first_text(&[row.get("managerNotes")]),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
    .to_lowercase()
}

/// `GroupModerationActionKey`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionKey {
    Kick,
    Ban,
    Unban,
    DeleteInvite,
    AcceptRequest,
    RejectRequest,
    BlockRequest,
    DeleteBlocked,
}

impl ActionKey {
    /// The key text (`action.key`), part of the running-action key.
    pub fn value(self) -> &'static str {
        match self {
            ActionKey::Kick => "kick",
            ActionKey::Ban => "ban",
            ActionKey::Unban => "unban",
            ActionKey::DeleteInvite => "delete-invite",
            ActionKey::AcceptRequest => "accept-request",
            ActionKey::RejectRequest => "reject-request",
            ActionKey::BlockRequest => "block-request",
            ActionKey::DeleteBlocked => "delete-blocked",
        }
    }

    /// `DANGER_ACTION_KEYS`.
    pub fn danger(self) -> bool {
        matches!(self, ActionKey::Ban | ActionKey::BlockRequest)
    }
}

/// `GroupModerationAction`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Action {
    pub key: ActionKey,
    pub label_key: &'static str,
    pub destructive: bool,
}

const fn action(key: ActionKey, label_key: &'static str, destructive: bool) -> Action {
    Action {
        key,
        label_key,
        destructive,
    }
}

/// `getGroupModerationActions`.
pub fn actions_for(tab: Tab, row: &Value) -> Vec<Action> {
    if row_user_id(row).is_empty() {
        return Vec::new();
    }
    match tab {
        Tab::Members => vec![
            action(ActionKey::Kick, "dialog.group_member_moderation.kick", true),
            action(ActionKey::Ban, "dialog.group_member_moderation.ban", true),
        ],
        Tab::Bans => vec![action(
            ActionKey::Unban,
            "dialog.group_member_moderation.unban",
            false,
        )],
        Tab::Invites => vec![action(
            ActionKey::DeleteInvite,
            "dialog.group_member_moderation.delete",
            true,
        )],
        Tab::Requests => vec![
            action(
                ActionKey::AcceptRequest,
                "dialog.group_member_moderation.accept",
                false,
            ),
            action(
                ActionKey::RejectRequest,
                "dialog.group_member_moderation.reject",
                true,
            ),
            action(
                ActionKey::BlockRequest,
                "dialog.group_member_moderation.block",
                true,
            ),
        ],
        Tab::Blocked => vec![action(
            ActionKey::DeleteBlocked,
            "dialog.group_member_moderation.delete",
            true,
        )],
        Tab::Logs => Vec::new(),
    }
}

/// The kind of a bulk action (`GroupModerationBatchAction`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BulkKind {
    Kick,
    Ban,
    Unban,
    SaveNote(String),
    AddRoles,
    RemoveRoles,
}

/// `buildGroupModerationBatchInput`'s targets: the role ids are the ones
/// still to add (not held yet) or remove (held).
pub fn batch_targets(
    kind: &BulkKind,
    role_ids: &[String],
    rows: &[Value],
) -> Vec<(String, Vec<String>)> {
    let mut normalized: Vec<String> = Vec::new();
    for id in role_ids
        .iter()
        .map(|id| id.trim())
        .filter(|id| !id.is_empty())
    {
        if !normalized.iter().any(|existing| existing == id) {
            normalized.push(id.to_string());
        }
    }
    rows.iter()
        .map(|row| {
            let current = row_role_ids(row);
            let targets = match kind {
                BulkKind::AddRoles => normalized
                    .iter()
                    .filter(|id| !current.contains(id))
                    .cloned()
                    .collect(),
                BulkKind::RemoveRoles => normalized
                    .iter()
                    .filter(|id| current.contains(id))
                    .cloned()
                    .collect(),
                _ => Vec::new(),
            };
            (row_user_id(row), targets)
        })
        .collect()
}

/// `extractGroupBanUserIds`: the distinct `usr_` ids in `input`, in order.
pub fn extract_ban_user_ids(input: &str) -> Vec<String> {
    const GROUPS: [usize; 5] = [8, 4, 4, 4, 12];
    let bytes = input.as_bytes();
    let mut found: Vec<String> = Vec::new();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        if &bytes[i..i + 4] == b"usr_" {
            let mut at = i + 4;
            let mut ok = true;
            for (n, len) in GROUPS.iter().enumerate() {
                if n > 0 {
                    if bytes.get(at) != Some(&b'-') {
                        ok = false;
                        break;
                    }
                    at += 1;
                }
                let end = at + len;
                if end > bytes.len() || !bytes[at..end].iter().all(u8::is_ascii_hexdigit) {
                    ok = false;
                    break;
                }
                at = end;
            }
            if ok {
                let id = input[i..at].to_string();
                if !found.contains(&id) {
                    found.push(id);
                }
                i = at;
                continue;
            }
        }
        i += 1;
    }
    found
}

/// `resolveGroupModerationBatchProgress`: the progress a runtime event
/// reports for this group's batch; `previous` is the event that was there
/// before the batch began.
pub fn resolve_batch_progress(
    busy: bool,
    current_endpoint: &str,
    current_user_id: &str,
    group_id: &str,
    event: Option<&Value>,
    previous: Option<&Value>,
) -> Option<(u32, u32)> {
    let payload = event?;
    if !busy || previous == Some(payload) {
        return None;
    }
    let text = |key: &str| payload.get(key).and_then(Value::as_str);
    if text("ownerUserId")? != current_user_id
        || text("endpoint")? != current_endpoint
        || text("groupId")? != group_id
    {
        return None;
    }
    let completed = payload.get("completed")?.as_u64()?;
    let total = payload.get("total")?.as_u64()?;
    Some((completed as u32, total as u32))
}

// -------------------------------------------------------------- Logs

/// `GroupAuditLogExportColumn`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportColumn {
    pub key: &'static str,
    pub label_key: &'static str,
}

/// `GROUP_AUDIT_LOG_EXPORT_COLUMNS`.
pub const EXPORT_COLUMNS: [ExportColumn; 5] = [
    ExportColumn {
        key: "created_at",
        label_key: "dialog.group_member_moderation.created_at",
    },
    ExportColumn {
        key: "eventType",
        label_key: "dialog.group_member_moderation.type",
    },
    ExportColumn {
        key: "actorDisplayName",
        label_key: "dialog.group_member_moderation.display_name",
    },
    ExportColumn {
        key: "description",
        label_key: "dialog.group_member_moderation.description",
    },
    ExportColumn {
        key: "data",
        label_key: "dialog.group_member_moderation.data",
    },
];

/// `formatCsvField`.
pub fn csv_field(text: &str) -> String {
    if text.contains(',') || text.contains('"') || text.chars().any(|c| (c as u32) <= 31) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_string()
    }
}

fn log_field(row: &Value, key: &str) -> String {
    if key == "data" {
        return match row.get("data") {
            None | Some(Value::Null) => String::new(),
            Some(data) => serde_json::to_string(data).unwrap_or_default(),
        };
    }
    match row.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

/// `buildGroupAuditLogCsv`.
pub fn build_audit_log_csv(rows: &[Value], selected: &[String]) -> String {
    let columns: Vec<&ExportColumn> = EXPORT_COLUMNS
        .iter()
        .filter(|c| selected.iter().any(|s| s == c.key))
        .collect();
    let header = columns.iter().map(|c| c.key).collect::<Vec<_>>().join(",");
    let mut lines = vec![header];
    for row in rows {
        lines.push(
            columns
                .iter()
                .map(|c| csv_field(&log_field(row, c.key)))
                .collect::<Vec<_>>()
                .join(","),
        );
    }
    lines.join("\n")
}

/// `groupAuditLogTargetUserId`.
pub fn log_target_user_id(row: &Value) -> String {
    let id = row
        .get("targetId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if id.starts_with("usr_") {
        id.to_string()
    } else {
        String::new()
    }
}

/// `formatGroupAuditLogTypeName`: `group.user.ban` reads `User Ban`.
pub fn format_log_type_name(value: &str) -> String {
    value
        .split('.')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .skip(1)
        .map(|part| {
            part.split(['-', '_'])
                .filter(|w| !w.is_empty())
                .map(|word| {
                    let mut chars = word.chars();
                    match chars.next() {
                        Some(first) => first.to_uppercase().chain(chars).collect::<String>(),
                        None => String::new(),
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `toggleGroupAuditLogType`.
pub fn toggle_log_type(selected: &[String], event_type: &str) -> Vec<String> {
    if selected.iter().any(|s| s == event_type) {
        selected
            .iter()
            .filter(|s| *s != event_type)
            .cloned()
            .collect()
    } else {
        let mut next = selected.to_vec();
        next.push(event_type.to_string());
        next
    }
}

/// `filterGroupAuditLogs`: by description.
pub fn filter_logs<'a>(rows: &'a [Value], search: &str) -> Vec<&'a Value> {
    let query = search.trim().to_lowercase();
    rows.iter()
        .filter(|row| {
            query.is_empty()
                || row
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_lowercase()
                    .contains(&query)
        })
        .collect()
}

/// `groupAuditLogUserName`.
pub fn log_user_name(rows: &[Value], user_id: &str) -> String {
    rows.iter()
        .filter(|row| row.get("actorId").and_then(Value::as_str) == Some(user_id))
        .find_map(|row| {
            row.get("actorDisplayName")
                .and_then(Value::as_str)
                .filter(|n| !n.is_empty())
        })
        .unwrap_or(user_id)
        .to_string()
}

const DIFF_VALUE_MAX: usize = 80;
const DIFF_ARRAY_MAX: usize = 5;

fn truncate_diff(text: String) -> String {
    if text.chars().count() > DIFF_VALUE_MAX {
        let cut: String = text.chars().take(DIFF_VALUE_MAX).collect();
        format!("{cut}…")
    } else {
        text
    }
}

/// `compactAuditLogDiffValue`.
fn compact_diff_value(value: Option<&Value>) -> String {
    match value {
        None => "—".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::Array(items)) => {
            let shown: Vec<String> = items
                .iter()
                .take(DIFF_ARRAY_MAX)
                .map(|v| compact_diff_value(Some(v)))
                .collect();
            let remaining = items.len().saturating_sub(DIFF_ARRAY_MAX);
            let more = if remaining > 0 {
                format!(", +{remaining} more")
            } else {
                String::new()
            };
            format!("[{}{}]", shown.join(", "), more)
        }
        Some(Value::Object(_)) => truncate_diff(
            value
                .and_then(|v| serde_json::to_string(v).ok())
                .unwrap_or_else(|| "[object]".to_string()),
        ),
        Some(Value::String(s)) => truncate_diff(s.clone()),
        Some(other) => truncate_diff(other.to_string()),
    }
}

/// `describeGroupAuditLogDataDiff`: `field: old → new` lines when `data` is
/// a map of `{old, new}` fields.
pub fn describe_log_diff(data: &Value) -> Option<Vec<String>> {
    let map = data.as_object()?;
    let is_diff = !map.is_empty()
        && map.values().all(|field| {
            field
                .as_object()
                .is_some_and(|f| f.contains_key("old") || f.contains_key("new"))
        });
    if !is_diff {
        return None;
    }
    Some(
        map.iter()
            .map(|(field, diff)| {
                format!(
                    "{field}: {} → {}",
                    compact_diff_value(diff.get("old")),
                    compact_diff_value(diff.get("new"))
                )
            })
            .collect(),
    )
}

/// `formatLogData`.
pub fn format_log_data(data: Option<&Value>) -> String {
    match data {
        None | Some(Value::Null) => String::new(),
        Some(value) => serde_json::to_string(value).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn staff_roles_and_moderators() {
        let group = json!({"roles": [
            {"id": "everyone", "permissions": []},
            {"id": "mod", "permissions": ["group-bans-manage"], "order": 2},
            {"id": "owner", "isManagementRole": true, "order": 1},
        ]});
        assert_eq!(staff_role_ids(&group), ["owner", "mod"]);
        let rows = [
            json!({"userId": "usr_a", "user": {"displayName": "Ayla"}}),
            json!({"user": {"id": "usr_b"}}),
            json!({"userId": "usr_a"}),
            json!({}),
        ];
        assert_eq!(
            staff_moderators(&rows),
            [
                ("usr_a".to_string(), "Ayla".to_string()),
                ("usr_b".to_string(), "usr_b".to_string()),
            ]
        );
    }

    #[test]
    fn row_fields_read_the_first_present_value() {
        let row = json!({"user": {"id": "usr_a", "displayName": "Ayla"}, "roleIds": ["r1", "r2"], "createdAt": "2024-01-01"});
        assert_eq!(row_user_id(&row), "usr_a");
        assert_eq!(row_label(&row), "Ayla");
        assert_eq!(row_date(&row), "2024-01-01");
        assert_eq!(row_label(&json!({})), "—");
        assert_eq!(row_label(&json!("x")), "x");
        let group = json!({"roles": [{"id": "r1", "name": "Mod"}]});
        assert_eq!(row_roles(&row, &group), "Mod, Role");
        assert_eq!(row_status(&json!({"membershipStatus": "member"})), "member");
        assert_eq!(row_note(&json!({"description": " ", "note": "n"})), "n");
        let nested = json!({"user": {"roleIds": ["x"]}});
        assert_eq!(row_role_ids(&nested), ["x"]);
    }

    #[test]
    fn status_tones_and_labels() {
        assert_eq!(status_tone("banned"), Tone::Danger);
        assert_eq!(status_tone("Invited"), Tone::Pending);
        assert_eq!(status_tone("member"), Tone::Active);
        assert_eq!(status_tone("—"), Tone::Neutral);
        assert_eq!(status_tone("other"), Tone::Neutral);
        assert!(status_label_key(" Member ").is_some());
        assert!(status_label_key("zzz").is_none());
    }

    #[test]
    fn actions_per_tab() {
        let row = json!({"userId": "usr_a"});
        let keys = |tab| {
            actions_for(tab, &row)
                .iter()
                .map(|a| a.key.value())
                .collect::<Vec<_>>()
        };
        assert_eq!(keys(Tab::Members), ["kick", "ban"]);
        assert_eq!(
            keys(Tab::Requests),
            ["accept-request", "reject-request", "block-request"]
        );
        assert_eq!(keys(Tab::Blocked), ["delete-blocked"]);
        assert!(keys(Tab::Logs).is_empty());
        assert!(actions_for(Tab::Members, &json!({})).is_empty());
    }

    #[test]
    fn search_text_joins_the_fields() {
        let row = json!({"userId": "usr_a", "displayName": "Ayla", "note": "Spam"});
        let text = row_search_text(&row, &json!({}));
        assert!(text.contains("ayla") && text.contains("spam") && text.contains("usr_a"));
    }

    #[test]
    fn batch_targets_only_change_missing_or_held_roles() {
        let rows = vec![
            json!({"userId": "usr_1", "roleIds": ["a"]}),
            json!({"userId": "usr_2", "roleIds": []}),
        ];
        let ids = vec![
            "a".to_string(),
            " b ".to_string(),
            "a".to_string(),
            "".to_string(),
        ];
        let add = batch_targets(&BulkKind::AddRoles, &ids, &rows);
        assert_eq!(add[0], ("usr_1".to_string(), vec!["b".to_string()]));
        assert_eq!(add[1].1, ["a", "b"]);
        let remove = batch_targets(&BulkKind::RemoveRoles, &ids, &rows);
        assert_eq!(remove[0].1, ["a"]);
        assert!(remove[1].1.is_empty());
        assert!(batch_targets(&BulkKind::Kick, &ids, &rows)[0].1.is_empty());
    }

    #[test]
    fn ban_ids_are_found_and_deduped() {
        let a = "usr_11111111-1111-1111-1111-111111111111";
        let b = "usr_AAAAAAAA-bbbb-CCCC-dddd-eeeeeeeeeeee";
        let input = format!("{a},{b}\nhttps://vrchat.com/home/user/{a} usr_short usr_1234");
        assert_eq!(extract_ban_user_ids(&input), [a, b]);
        assert!(extract_ban_user_ids("nothing").is_empty());
        assert!(extract_ban_user_ids("usr_11111111-1111-1111-1111-11111111111").is_empty());
    }

    #[test]
    fn csv_quotes_when_needed() {
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_field("line\nbreak"), "\"line\nbreak\"");
        let rows = vec![
            json!({"created_at": "t", "eventType": "group.ban", "description": "x, y", "data": {"a": 1}}),
        ];
        let cols = vec![
            "created_at".to_string(),
            "description".to_string(),
            "data".to_string(),
        ];
        assert_eq!(
            build_audit_log_csv(&rows, &cols),
            "created_at,description,data\nt,\"x, y\",\"{\"\"a\"\":1}\""
        );
    }

    #[test]
    fn log_helpers() {
        assert_eq!(format_log_type_name("group.user.ban"), "User Ban");
        assert_eq!(
            format_log_type_name("group.instance.kick_all"),
            "Instance Kick All"
        );
        assert_eq!(format_log_type_name("single"), "");
        assert_eq!(toggle_log_type(&["a".into()], "b"), ["a", "b"]);
        assert_eq!(toggle_log_type(&["a".into(), "b".into()], "a"), ["b"]);
        assert_eq!(log_target_user_id(&json!({"targetId": " usr_1 "})), "usr_1");
        assert_eq!(log_target_user_id(&json!({"targetId": "wrld_1"})), "");
        let rows = vec![
            json!({"description": "Banned Bob", "actorId": "usr_a", "actorDisplayName": "Ayla"}),
        ];
        assert_eq!(filter_logs(&rows, "bob").len(), 1);
        assert_eq!(filter_logs(&rows, "zzz").len(), 0);
        assert_eq!(filter_logs(&rows, " ").len(), 1);
        assert_eq!(log_user_name(&rows, "usr_a"), "Ayla");
        assert_eq!(log_user_name(&rows, "usr_z"), "usr_z");
    }

    #[test]
    fn batch_progress_needs_the_same_group_and_a_new_event() {
        let event = json!({"ownerUserId": "usr_a", "endpoint": "e", "groupId": "grp_1", "completed": 2, "total": 5});
        let go = |busy, group, previous| {
            resolve_batch_progress(busy, "e", "usr_a", group, Some(&event), previous)
        };
        assert_eq!(go(true, "grp_1", None), Some((2, 5)));
        assert_eq!(go(false, "grp_1", None), None);
        assert_eq!(go(true, "grp_2", None), None);
        assert_eq!(go(true, "grp_1", Some(&event)), None);
        assert_eq!(
            resolve_batch_progress(true, "other", "usr_a", "grp_1", Some(&event), None),
            None
        );
        assert_eq!(
            resolve_batch_progress(true, "e", "usr_a", "grp_1", None, None),
            None
        );
    }

    #[test]
    fn diffs_are_described_per_field() {
        let data =
            json!({"name": {"old": "A", "new": "B"}, "tags": {"new": [1, 2, 3, 4, 5, 6, 7]}});
        let lines = describe_log_diff(&data).unwrap();
        assert!(lines.contains(&"name: A → B".to_string()));
        assert!(lines.contains(&"tags: — → [1, 2, 3, 4, 5, +2 more]".to_string()));
        assert!(describe_log_diff(&json!({"x": 1})).is_none());
        assert!(describe_log_diff(&json!({})).is_none());
        assert!(describe_log_diff(&json!([1])).is_none());
        let long = "x".repeat(100);
        let lines = describe_log_diff(&json!({"f": {"old": long}})).unwrap();
        assert!(lines[0].contains('…'));
        assert_eq!(format_log_data(Some(&json!({"a": 1}))), "{\"a\":1}");
        assert_eq!(format_log_data(None), "");
    }
}
