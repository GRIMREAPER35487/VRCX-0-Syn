//! "Mark all as seen" for the VRChat notification center: which notifications
//! get dismissed through their `delete` response and which are only marked
//! seen. Runs on the rows the center has loaded (same query, same limit).

use chrono::DateTime;
use serde::Serialize;
use serde_json::Value;
use vrcx_0_contracts::notifications::NotificationListItemOutput;
use vrcx_0_core::json::RawJson;

use super::{NotificationMarkSeenBatchItem, NotificationTarget};

/// Notifications from the last day with a dismiss button are dismissed too.
pub const RECENT_WINDOW_MS: i64 = 24 * 60 * 60 * 1000;
const DISMISS_RESPONSE_TYPE: &str = "delete";

/// Progress of a running "mark all as seen", pushed as an event.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct NotificationMarkAllSeenProgress {
    pub total: u32,
    pub done: u32,
    /// The notification being dismissed right now, or empty.
    pub active_id: String,
    /// Dismisses still to run.
    pub queued_ids: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct NotificationMarkAllSeenResult {
    pub failed_ids: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct NotificationDismiss {
    pub target: NotificationTarget,
    pub response_data: RawJson,
    /// Unseen notifications fall back to "mark seen" if dismissing fails.
    pub unseen: bool,
}

#[derive(Clone, Debug, Default)]
pub struct NotificationMarkAllSeenPlan {
    pub read: Vec<NotificationMarkSeenBatchItem>,
    pub dismiss: Vec<NotificationDismiss>,
}

fn is_unseen(row: &NotificationListItemOutput) -> bool {
    let action_required_v1 = row.version != 2 && row.r#type == "friendRequest";
    (row.version == 2 || action_required_v1) && !row.seen && !row.expired
}

fn is_unread_invite(row: &NotificationListItemOutput) -> bool {
    matches!(row.r#type.as_str(), "invite" | "requestInvite") && !row.seen && !row.expired
}

fn created_at_ms(row: &NotificationListItemOutput) -> i64 {
    let raw = if row.created_at_legacy.is_empty() {
        &row.created_at
    } else {
        &row.created_at_legacy
    };
    DateTime::parse_from_rfc3339(raw)
        .map(|time| time.timestamp_millis())
        .unwrap_or(0)
}

fn dismiss_response(row: &NotificationListItemOutput) -> Option<&Value> {
    row.responses.as_array()?.iter().find(|response| {
        response.get("type").and_then(Value::as_str) == Some(DISMISS_RESPONSE_TYPE)
    })
}

fn mark_seen_item(row: &NotificationListItemOutput) -> Option<NotificationMarkSeenBatchItem> {
    let id = row.id.trim();
    (!id.is_empty()).then(|| NotificationMarkSeenBatchItem {
        id: id.to_string(),
        version: if row.version == 0 { 1 } else { row.version },
    })
}

pub fn plan_mark_all_seen(
    rows: &[NotificationListItemOutput],
    now_ms: i64,
) -> NotificationMarkAllSeenPlan {
    let recent_cutoff = now_ms - RECENT_WINDOW_MS;
    let mut plan = NotificationMarkAllSeenPlan::default();
    for row in rows {
        let unseen = is_unseen(row);
        let response = dismiss_response(row);
        let recent_dismissible =
            !unseen && !row.expired && created_at_ms(row) > recent_cutoff && response.is_some();
        if !(unseen || is_unread_invite(row) || recent_dismissible) {
            continue;
        }
        let Some(item) = mark_seen_item(row) else {
            continue;
        };
        match response.filter(|_| unseen || recent_dismissible) {
            Some(response) => plan.dismiss.push(NotificationDismiss {
                target: NotificationTarget {
                    id: item.id,
                    version: item.version,
                    notification_type: row.r#type.clone(),
                    sender_user_id: row.sender_user_id.clone(),
                },
                response_data: RawJson(response.get("data").cloned().unwrap_or(Value::Null)),
                unseen,
            }),
            None => plan.read.push(item),
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: &str = "2026-12-04T12:00:00Z";

    fn now_ms() -> i64 {
        DateTime::parse_from_rfc3339(NOW)
            .unwrap()
            .timestamp_millis()
    }

    fn row(
        id: &str,
        version: i64,
        kind: &str,
        seen: bool,
        created_at: &str,
    ) -> NotificationListItemOutput {
        NotificationListItemOutput {
            id: id.to_string(),
            version,
            created_at: created_at.to_string(),
            created_at_legacy: created_at.to_string(),
            updated_at: String::new(),
            expires_at: String::new(),
            r#type: kind.to_string(),
            link: String::new(),
            link_text: String::new(),
            message: String::new(),
            title: String::new(),
            image_url: String::new(),
            seen,
            sender_user_id: "usr_sender".to_string(),
            sender_username: String::new(),
            receiver_user_id: String::new(),
            data: json!({}),
            responses: json!([]),
            details: json!({}),
            location: String::new(),
            expired: false,
            group_key: None,
        }
    }

    fn with_dismiss(mut row: NotificationListItemOutput) -> NotificationListItemOutput {
        row.responses = json!([{ "type": "accept" }, { "type": "delete", "data": "x" }]);
        row
    }

    #[test]
    fn unseen_with_dismiss_is_dismissed_others_are_marked_seen() {
        let rows = vec![
            with_dismiss(row("n1", 2, "group.announcement", false, NOW)),
            row("n2", 2, "group.announcement", false, NOW),
            row("n3", 1, "invite", false, "2020-01-01T00:00:00Z"),
            row("n4", 1, "friendRequest", false, NOW),
        ];
        let plan = plan_mark_all_seen(&rows, now_ms());
        assert_eq!(
            plan.dismiss
                .iter()
                .map(|d| d.target.id.as_str())
                .collect::<Vec<_>>(),
            ["n1"]
        );
        assert!(plan.dismiss[0].unseen);
        assert_eq!(plan.dismiss[0].response_data.0, json!("x"));
        assert_eq!(
            plan.read
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            ["n2", "n3", "n4"]
        );
    }

    #[test]
    fn seen_recent_notifications_with_dismiss_are_dismissed_old_ones_left() {
        let rows = vec![
            with_dismiss(row(
                "recent",
                2,
                "group.announcement",
                true,
                "2026-12-04T01:00:00Z",
            )),
            with_dismiss(row(
                "old",
                2,
                "group.announcement",
                true,
                "2026-12-01T00:00:00Z",
            )),
            row("seen", 2, "group.announcement", true, NOW),
        ];
        let plan = plan_mark_all_seen(&rows, now_ms());
        assert_eq!(plan.dismiss.len(), 1);
        assert_eq!(plan.dismiss[0].target.id, "recent");
        assert!(!plan.dismiss[0].unseen);
        assert!(plan.read.is_empty());
    }

    #[test]
    fn expired_and_seen_v1_rows_are_skipped() {
        let mut expired = row("e", 2, "group.announcement", false, NOW);
        expired.expired = true;
        let rows = vec![
            expired,
            row("v1", 1, "message", false, NOW),
            row("inv", 1, "invite", true, NOW),
        ];
        let plan = plan_mark_all_seen(&rows, now_ms());
        assert!(plan.read.is_empty() && plan.dismiss.is_empty());
    }
}
