//! The friend log's pure logic: `friendLogRows.ts` (row ordering, the
//! "dirty" display-name rule, row keys), `friendLogState.ts` (page sizes,
//! saved type filters) and the query helpers of `useFriendLogRows`.

use std::cmp::Ordering;

use chrono::{DateTime, Local, NaiveDate, TimeZone};
use vrcx_0_contracts::friend_log::FriendLogHistoryOutput;

/// `FRIEND_LOG_TYPES` (`domain/friends/friendLog`), in menu order.
pub const FRIEND_LOG_TYPES: [&str; 6] = [
    "Friend",
    "Unfriend",
    "FriendRequest",
    "CancelFriendRequest",
    "DisplayName",
    "TrustLevel",
];

/// `FRIEND_LOG_TYPE_GROUPS`: label key and the types under it.
pub const FRIEND_LOG_TYPE_GROUPS: [(&str, [&str; 2]); 3] = [
    (
        "view.friend_log.groups.relationships",
        ["Friend", "Unfriend"],
    ),
    (
        "view.friend_log.groups.requests",
        ["FriendRequest", "CancelFriendRequest"],
    ),
    (
        "view.friend_log.groups.profile_changes",
        ["DisplayName", "TrustLevel"],
    ),
];

/// `DEFAULT_PAGE_SIZES`.
pub const DEFAULT_PAGE_SIZES: [usize; 6] = [10, 15, 20, 25, 50, 100];

/// `FRIEND_HISTORY_PAGE_SIZE`.
pub const HISTORY_PAGE_SIZE: usize = 80;

/// `UNKNOWN_FRIEND_LOG_DISPLAY_NAME`.
pub const UNKNOWN_NAME: &str = "Unknown";

/// `FriendLogRow`: a history row and the name it resolved to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FriendLogRow {
    pub row_id: i64,
    pub created_at: String,
    pub kind: String,
    pub user_id: String,
    pub display_name: String,
    pub friend_number: i64,
    pub previous_display_name: String,
    pub trust_level: String,
    pub previous_trust_level: String,
    /// `resolvedDisplayName`.
    pub resolved: String,
}

impl FriendLogRow {
    /// `normalizeFriendLogHistoryRow`: only the fields the type uses are
    /// kept.
    pub fn from_output(row: FriendLogHistoryOutput) -> Self {
        let kind = row.r#type;
        let is_name = kind == "DisplayName";
        let is_trust = kind == "TrustLevel";
        Self {
            row_id: row.row_id,
            created_at: row.created_at,
            kind,
            user_id: row.user_id,
            display_name: row.display_name,
            friend_number: row.friend_number,
            previous_display_name: if is_name {
                row.previous_display_name
            } else {
                String::new()
            },
            trust_level: if is_trust {
                row.trust_level
            } else {
                String::new()
            },
            previous_trust_level: if is_trust {
                row.previous_trust_level
            } else {
                String::new()
            },
            resolved: String::new(),
        }
    }

    /// `getFriendLogRowKey`.
    pub fn key(&self, owner: &str) -> String {
        let owner = owner.trim();
        if self.row_id > 0 {
            format!("{owner}:row:{}", self.row_id)
        } else {
            format!(
                "{owner}:composite:{}:{}:{}",
                self.created_at, self.kind, self.user_id
            )
        }
    }

    /// `renderUserCell`'s `displayName`.
    pub fn shown_name(&self) -> &str {
        if !self.resolved.is_empty() {
            &self.resolved
        } else if !self.display_name.is_empty() {
            &self.display_name
        } else {
            &self.user_id
        }
    }
}

/// `Date.parse` on the ISO timestamps (milliseconds).
fn parse_ms(value: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|d| d.timestamp_millis())
}

/// The date column's order: by time, then by row id (`sortRows`).
pub fn compare_dates(a: &FriendLogRow, b: &FriendLogRow) -> Ordering {
    match (parse_ms(&a.created_at), parse_ms(&b.created_at)) {
        (Some(l), Some(r)) if l != r => l.cmp(&r),
        _ => a.row_id.cmp(&b.row_id),
    }
}

/// `sortRows`: newest first.
pub fn sort_rows(rows: &mut [FriendLogRow]) {
    rows.sort_by(|a, b| compare_dates(b, a));
}

/// `isUserId`.
fn is_user_id_like(value: &str) -> bool {
    vrcx_0_core::vrchat_ids::is_user_id(value)
}

/// `resolveDisplayNameCandidate`: a stored name is "dirty" when older
/// builds wrote the user id (or "Unknown") instead of a name; those read as
/// missing so another source can supply it.
pub fn name_candidate(value: &str, user_id: &str) -> String {
    let value = value.trim();
    if value.is_empty()
        || value == user_id.trim()
        || value == UNKNOWN_NAME
        || is_user_id_like(value)
    {
        String::new()
    } else {
        value.to_string()
    }
}

/// `excludedTypes`: Unfriend rows are left out while they are hidden and
/// not asked for.
pub fn excluded_types(hide_unfriends: bool, selected: &[String]) -> Vec<String> {
    if hide_unfriends && !selected.iter().any(|t| t == "Unfriend") {
        vec!["Unfriend".to_string()]
    } else {
        Vec::new()
    }
}

/// The rows the committed search keeps (`orderedRows`): the resolved name
/// contains the query. In search mode they come newest first.
pub fn ordered_rows(rows: &[FriendLogRow], query: &str, search_mode: bool) -> Vec<FriendLogRow> {
    let query = query.trim().to_lowercase();
    let mut out: Vec<FriendLogRow> = if query.is_empty() {
        rows.to_vec()
    } else {
        rows.iter()
            .filter(|r| r.resolved.to_lowercase().contains(&query))
            .cloned()
            .collect()
    };
    if search_mode {
        sort_rows(&mut out);
    }
    out
}

/// What `loadOlder` leaves: the older rows (not already loaded or
/// deleted) appended, and when the window is over the table limit the rows
/// dropped from the top. Returns the rows and the last dropped row (the
/// window then starts after it).
pub fn append_older(
    current: &[FriendLogRow],
    older: Vec<FriendLogRow>,
    deleted: &std::collections::HashSet<i64>,
    max_rows: usize,
) -> (Vec<FriendLogRow>, Option<FriendLogRow>) {
    let seen: std::collections::HashSet<i64> = current.iter().map(|r| r.row_id).collect();
    let mut next: Vec<FriendLogRow> = current.to_vec();
    next.extend(
        older
            .into_iter()
            .filter(|r| !seen.contains(&r.row_id) && !deleted.contains(&r.row_id)),
    );
    let limit = max_rows.max(HISTORY_PAGE_SIZE);
    let removed = next.len().saturating_sub(limit);
    let boundary = if removed > 0 {
        next.drain(..removed).next_back()
    } else {
        None
    };
    (next, boundary)
}

/// `toIsoRangeStart` / `toIsoRangeEnd`: a local day's first or last moment
/// in UTC ISO form.
pub fn iso_range(day: &str, end: bool) -> String {
    let Ok(date) = NaiveDate::parse_from_str(day.trim(), "%Y-%m-%d") else {
        return String::new();
    };
    let time = if end {
        date.and_hms_milli_opt(23, 59, 59, 999)
    } else {
        date.and_hms_opt(0, 0, 0)
    };
    time.and_then(|t| Local.from_local_datetime(&t).earliest())
        .map(|t| {
            t.with_timezone(&chrono::Utc)
                .format("%Y-%m-%dT%H:%M:%S%.3fZ")
                .to_string()
        })
        .unwrap_or_default()
}

/// `parseTypeFilters`: the saved JSON list, known types only.
pub fn parse_type_filters(saved: &str) -> Vec<String> {
    serde_json::from_str::<Vec<serde_json::Value>>(saved)
        .map(|list| {
            list.into_iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .filter(|t| FRIEND_LOG_TYPES.contains(&t.as_str()))
                .collect()
        })
        .unwrap_or_default()
}

/// `sanitizePageSizes`.
pub fn sanitize_page_sizes(values: &[i64]) -> Vec<usize> {
    let mut sizes: Vec<usize> = values
        .iter()
        .filter(|n| **n > 0 && **n <= 1000)
        .map(|n| *n as usize)
        .collect();
    sizes.sort_unstable();
    sizes.dedup();
    if sizes.is_empty() {
        DEFAULT_PAGE_SIZES.to_vec()
    } else {
        sizes
    }
}

/// `resolvePageSize`: a size from `sizes`, the nearest to the candidate
/// when it is not one.
pub fn resolve_page_size(candidate: i64, sizes: &[usize], fallback: usize) -> usize {
    let first = sizes.first().copied().unwrap_or(DEFAULT_PAGE_SIZES[0]);
    let nearest = |value: usize| {
        sizes
            .iter()
            .copied()
            .reduce(|prev, size| {
                if size.abs_diff(value) < prev.abs_diff(value) {
                    size
                } else {
                    prev
                }
            })
            .unwrap_or(first)
    };
    if candidate > 0 {
        let c = candidate as usize;
        return if sizes.contains(&c) { c } else { nearest(c) };
    }
    if sizes.contains(&fallback) {
        fallback
    } else {
        nearest(fallback)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn row(id: i64, at: &str) -> FriendLogRow {
        FriendLogRow {
            row_id: id,
            created_at: at.into(),
            kind: "Friend".into(),
            user_id: "usr_00000000-0000-0000-0000-000000000001".into(),
            ..Default::default()
        }
    }

    #[test]
    fn rows_sort_newest_first_then_by_id() {
        let mut rows = vec![
            row(1, "2026-01-01T00:00:00Z"),
            row(3, "2026-01-02T00:00:00Z"),
            row(2, "2026-01-02T00:00:00Z"),
        ];
        sort_rows(&mut rows);
        let ids: Vec<i64> = rows.iter().map(|r| r.row_id).collect();
        assert_eq!(ids, [3, 2, 1]);
    }

    #[test]
    fn dirty_names_read_as_missing() {
        let id = "usr_00000000-0000-0000-0000-000000000001";
        assert_eq!(name_candidate("  Alice ", id), "Alice");
        assert_eq!(name_candidate("", id), "");
        assert_eq!(name_candidate(id, id), "");
        assert_eq!(name_candidate("Unknown", id), "");
        assert_eq!(
            name_candidate("usr_00000000-0000-0000-0000-000000000002", id),
            ""
        );
    }

    #[test]
    fn row_keys_use_the_id_then_the_fields() {
        assert_eq!(row(5, "t").key(" usr_a "), "usr_a:row:5");
        let key = row(0, "2026-01-01T00:00:00Z").key("usr_a");
        assert!(key.starts_with("usr_a:composite:2026-01-01T00:00:00Z:Friend:usr_"));
    }

    #[test]
    fn unfriends_are_excluded_only_while_hidden_and_not_chosen() {
        assert_eq!(excluded_types(true, &[]), ["Unfriend"]);
        assert!(excluded_types(true, &["Unfriend".to_string()]).is_empty());
        assert!(excluded_types(false, &[]).is_empty());
    }

    #[test]
    fn search_keeps_matching_names_newest_first() {
        let mut a = row(1, "2026-01-01T00:00:00Z");
        a.resolved = "Alice".into();
        let mut b = row(2, "2026-01-02T00:00:00Z");
        b.resolved = "alicia".into();
        let mut c = row(3, "2026-01-03T00:00:00Z");
        c.resolved = "Bob".into();
        let rows = [a, b, c];
        let found = ordered_rows(&rows, " ALI ", true);
        let ids: Vec<i64> = found.iter().map(|r| r.row_id).collect();
        assert_eq!(ids, [2, 1]);
        assert_eq!(ordered_rows(&rows, "", false).len(), 3);
    }

    #[test]
    fn older_rows_append_without_repeats_and_trim_the_top() {
        let current: Vec<FriendLogRow> = (1..=80).rev().map(|i| row(i, "t")).collect();
        let older: Vec<FriendLogRow> = (60..=100).rev().map(|i| row(i, "t")).collect();
        // 80 ids 80..1 kept; 100..81 are new, 60..80 repeat.
        let deleted = HashSet::from([90]);
        let (rows, boundary) = append_older(&current, older, &deleted, 90);
        // 80 kept + 19 new, 9 dropped from the top: ids 80..72 go.
        assert_eq!(boundary.map(|r| r.row_id), Some(72));
        assert_eq!(rows.len(), 90);
        assert!(!rows.iter().any(|r| r.row_id == 90));
        let (rows, boundary) = append_older(&current, Vec::new(), &deleted, 500);
        assert_eq!((rows.len(), boundary), (80, None));
    }

    #[test]
    fn saved_types_keep_only_known_ones() {
        assert_eq!(
            parse_type_filters(r#"["Friend","Nope","TrustLevel",3]"#),
            ["Friend", "TrustLevel"]
        );
        assert!(parse_type_filters("nope").is_empty());
    }

    #[test]
    fn page_sizes_are_sanitized_and_resolved() {
        assert_eq!(sanitize_page_sizes(&[50, 10, 10, -1, 5000]), [10, 50]);
        assert_eq!(sanitize_page_sizes(&[]), DEFAULT_PAGE_SIZES);
        assert_eq!(resolve_page_size(20, &[10, 20, 50], 15), 20);
        assert_eq!(resolve_page_size(24, &[10, 20, 50], 15), 20);
        assert_eq!(resolve_page_size(0, &[10, 20, 50], 15), 10);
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
