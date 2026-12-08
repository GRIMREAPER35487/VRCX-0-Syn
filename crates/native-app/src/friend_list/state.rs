//! The friend list's table state (`friendListState.ts`): the column ids,
//! the sorting, page sizes and visibility the saved layout may hold, and the
//! search scopes.

use serde_json::Value;

pub const DEFAULT_PAGE_SIZES: [usize; 6] = [10, 15, 20, 25, 50, 100];

/// `FRIEND_LIST_SEARCH_FILTERS`: the scope id and its label key.
pub const SEARCH_FILTERS: [(&str, &str); 7] = [
    (
        "displayName",
        "view.friend_list.search_filters.display_name",
    ),
    ("username", "view.friend_list.search_filters.username"),
    ("rank", "view.friend_list.search_filters.rank"),
    ("status", "view.friend_list.search_filters.status"),
    ("note", "view.friend_list.search_filters.note"),
    ("memo", "view.friend_list.search_filters.memo"),
    ("bio", "view.friend_list.search_filters.bio"),
];

/// The columns the table draws, in order (`VISIBLE_COLUMN_IDS` and the
/// columns of `useFriendListColumns`).
pub const COLUMN_IDS: [&str; 17] = [
    "leftSpacer",
    "bulkSelect",
    "friendNumber",
    "avatar",
    "displayName",
    "rank",
    "status",
    "language",
    "bioLink",
    "joinCount",
    "timeTogether",
    "lastSeen",
    "mutualFriends",
    "lastActivity",
    "lastLogin",
    "dateJoined",
    "unfriend",
];

/// The sort a saved layout falls back to: `friendNumber`, descending.
pub const DEFAULT_SORT: (&str, bool) = ("friendNumber", true);

/// `sanitizeFriendListSorting`: the saved column and direction when the
/// column can be sorted (`displayName` cannot), else the default.
pub fn sanitize_sorting(id: Option<&str>, desc: bool) -> (String, bool) {
    match id {
        Some(id) if id != "displayName" && COLUMN_IDS.contains(&id) => (id.to_string(), desc),
        _ => (DEFAULT_SORT.0.to_string(), DEFAULT_SORT.1),
    }
}

/// `sanitizeFriendListPageSizes`.
pub fn sanitize_page_sizes(value: &[i64]) -> Vec<usize> {
    let mut sizes: Vec<usize> = value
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

/// The columns the column menu can hide: not the spacer, the bulk checkbox
/// (shown by the bulk mode), `friendNumber` (always shown) or the name.
pub const HIDEABLE: [&str; 13] = [
    "avatar",
    "rank",
    "status",
    "language",
    "bioLink",
    "joinCount",
    "timeTogether",
    "lastSeen",
    "mutualFriends",
    "lastActivity",
    "lastLogin",
    "dateJoined",
    "unfriend",
];

/// `sanitizeFriendListColumnVisibility`: the hidden columns that exist
/// (`friendNumber` is never hidden).
pub fn sanitize_hidden(hidden: &[String]) -> Vec<String> {
    HIDEABLE
        .iter()
        .filter(|id| hidden.iter().any(|h| h == **id))
        .map(|id| id.to_string())
        .collect()
}

/// `resolveFriendListPageSize`: `candidate` when offered, else the nearest
/// offered size; with no usable candidate `fallback`, or its nearest.
pub fn resolve_page_size(candidate: Option<i64>, sizes: &[usize], fallback: usize) -> usize {
    let nearest = |value: usize| -> usize {
        sizes
            .iter()
            .copied()
            .reduce(|previous, size| {
                if size.abs_diff(value) < previous.abs_diff(value) {
                    size
                } else {
                    previous
                }
            })
            .unwrap_or(DEFAULT_PAGE_SIZES[0])
    };
    match candidate {
        Some(n) if n > 0 => {
            let n = n as usize;
            if sizes.contains(&n) {
                n
            } else {
                nearest(n)
            }
        }
        _ if sizes.contains(&fallback) => fallback,
        _ => nearest(fallback),
    }
}

/// The saved layout as the native app keeps it in config.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavedLayout {
    pub hidden: Vec<String>,
    pub sort: Option<(String, bool)>,
    pub locked: bool,
    /// `columnOrder`: every column id, in display order.
    pub order: Vec<String>,
    /// `columnSizing`: whole-pixel widths by column id.
    pub sizing: std::collections::BTreeMap<String, u32>,
}

impl SavedLayout {
    pub fn parse(raw: &str) -> Self {
        let Ok(value) = serde_json::from_str::<Value>(raw) else {
            return Self::default();
        };
        let hidden: Vec<String> = value
            .get("hidden")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default();
        let sort = value
            .get("sorting")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .map(|entry| {
                sanitize_sorting(
                    entry.get("id").and_then(Value::as_str),
                    entry.get("desc").and_then(Value::as_bool).unwrap_or(false),
                )
            });
        let table = vrcx_0_native_kit::data_table::TableLayout::from_value(&value);
        Self {
            hidden: sanitize_hidden(&hidden),
            sort,
            locked: value
                .get("columnOrderLocked")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            order: table.column_order,
            sizing: table.column_sizing,
        }
    }

    pub fn to_json(&self) -> String {
        let (id, desc) = self
            .sort
            .clone()
            .unwrap_or((DEFAULT_SORT.0.to_string(), DEFAULT_SORT.1));
        serde_json::json!({
            "hidden": self.hidden,
            "sorting": [{ "id": id, "desc": desc }],
            "columnOrderLocked": self.locked,
            "columnOrder": self.order,
            "columnSizing": self.sizing,
        })
        .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unusable_sorting_falls_back_to_the_default() {
        assert_eq!(
            sanitize_sorting(Some("unknown"), false),
            ("friendNumber".to_string(), true)
        );
        assert_eq!(
            sanitize_sorting(Some("displayName"), false),
            ("friendNumber".to_string(), true)
        );
        assert_eq!(
            sanitize_sorting(Some("lastSeen"), true),
            ("lastSeen".to_string(), true)
        );
        assert_eq!(
            sanitize_sorting(None, true),
            ("friendNumber".to_string(), true)
        );
    }

    #[test]
    fn page_sizes_keep_the_valid_ones_sorted() {
        assert_eq!(sanitize_page_sizes(&[50, 10, 25, 10]), [10, 25, 50]);
        assert_eq!(sanitize_page_sizes(&[0, -3]), DEFAULT_PAGE_SIZES);
        assert_eq!(sanitize_page_sizes(&[]), DEFAULT_PAGE_SIZES);
    }

    #[test]
    fn page_size_resolves_to_an_offered_size() {
        assert_eq!(resolve_page_size(Some(50), &[10, 25, 50], 25), 50);
        assert_eq!(resolve_page_size(Some(999), &[10, 25, 50], 25), 50);
        assert_eq!(resolve_page_size(None, &[10, 25, 50], 25), 25);
        assert_eq!(resolve_page_size(None, &[], 25), 10);
    }

    #[test]
    fn hidden_columns_keep_friend_number_visible() {
        let saved = vec![
            "friendNumber".to_string(),
            "avatar".to_string(),
            "status".to_string(),
            "unknown".to_string(),
        ];
        assert_eq!(sanitize_hidden(&saved), ["avatar", "status"]);
    }

    #[test]
    fn layout_round_trips() {
        let layout = SavedLayout {
            hidden: vec!["avatar".into()],
            sort: Some(("lastSeen".into(), false)),
            locked: true,
            order: vec!["avatar".into(), "friendNumber".into()],
            sizing: [("avatar".to_string(), 64)].into(),
        };
        assert_eq!(SavedLayout::parse(&layout.to_json()), layout);
        assert_eq!(SavedLayout::parse("not json"), SavedLayout::default());
    }
}
