//! Sidebar order of the friend roster, computed once in Rust and sent to the UI
//! instead of every client re-sorting the roster on each realtime batch.
//!
//! Order inside each section: friends with a friend number first (ascending),
//! then by display name (case-insensitive, Unicode collation like the
//! browser's `localeCompare`), then by user id.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::LazyLock;

use icu_collator::options::CollatorOptions;
use icu_collator::{Collator, CollatorBorrowed};

use vrcx_0_core::derived_keys;
use vrcx_0_core::friends::FriendRecord;
use vrcx_0_core::json::JsonExt;
use vrcx_0_core::presence::{PresenceEntry, PresenceView};

use crate::realtime::FriendRosterOrdering;

fn section(view: &PresenceView) -> usize {
    match view {
        PresenceView::Online { .. } | PresenceView::PendingOffline { .. } => 0,
        PresenceView::Active { .. } => 1,
        PresenceView::Offline => 2,
    }
}

fn friend_number(record: &FriendRecord) -> i64 {
    record
        .extra
        .i64_field(derived_keys::FRIEND_NUMBER)
        .or_else(|| record.extra.i64_field("friendNumber"))
        .unwrap_or(0)
}

/// Root-locale collation, the order `localeCompare` gives for most locales:
/// accented letters sort next to their base letter, not after "z".
static NAME_COLLATOR: LazyLock<CollatorBorrowed<'static>> = LazyLock::new(|| {
    Collator::try_new(Default::default(), CollatorOptions::default())
        .expect("compiled root collation data")
});

struct SortKey {
    id: String,
    number: i64,
    name: String,
}

impl SortKey {
    fn new(id: &str, record: &FriendRecord) -> Self {
        let display = record.display_name.trim();
        let name = if display.is_empty() { id } else { display };
        Self {
            id: id.to_string(),
            number: friend_number(record).max(0),
            name: name.to_lowercase(),
        }
    }

    fn cmp(&self, other: &Self) -> Ordering {
        match (self.number > 0, other.number > 0) {
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            (true, true) if self.number != other.number => {
                return self.number.cmp(&other.number);
            }
            _ => {}
        }
        NAME_COLLATOR
            .compare(&self.name, &other.name)
            .then_with(|| self.id.cmp(&other.id))
    }
}

pub(crate) fn build_ordering<'a>(
    entries: impl IntoIterator<Item = (&'a str, &'a FriendRecord, PresenceView)>,
) -> FriendRosterOrdering {
    let mut sections: [Vec<SortKey>; 3] = Default::default();
    for (id, record, view) in entries {
        sections[section(&view)].push(SortKey::new(id, record));
    }
    let [online, active, offline] = sections.map(|mut keys| {
        keys.sort_by(SortKey::cmp);
        keys.into_iter().map(|key| key.id).collect::<Vec<_>>()
    });
    FriendRosterOrdering {
        online_ids: online,
        active_ids: active,
        offline_ids: offline,
    }
}

/// Order for a snapshot built outside the live roster (pending baseline).
pub(crate) fn snapshot_ordering(
    friends_by_id: &HashMap<String, FriendRecord>,
    presence_by_id: &HashMap<String, PresenceEntry>,
) -> FriendRosterOrdering {
    build_ordering(friends_by_id.iter().map(|(user_id, record)| {
        let view = presence_by_id
            .get(user_id)
            .map(|entry| entry.view.clone())
            .unwrap_or(PresenceView::Offline);
        (user_id.as_str(), record, view)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn record(id: &str, name: &str, number: Option<i64>) -> FriendRecord {
        let mut value = json!({ "id": id, "displayName": name });
        if let Some(number) = number {
            value[derived_keys::FRIEND_NUMBER] = json!(number);
        }
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn groups_by_presence_and_sorts_numbered_friends_first() {
        let a = record("usr_a", "zed", Some(2));
        let b = record("usr_b", "Amy", None);
        let c = record("usr_c", "bob", Some(1));
        let d = record("usr_d", "carl", None);
        let e = record("usr_e", "", None);
        let ordering = build_ordering([
            ("usr_a", &a, PresenceView::Offline),
            ("usr_b", &b, PresenceView::Offline),
            ("usr_c", &c, PresenceView::Offline),
            (
                "usr_d",
                &d,
                PresenceView::Active {
                    platform: "standalonewindows".into(),
                },
            ),
            ("usr_e", &e, PresenceView::Offline),
        ]);
        assert_eq!(ordering.online_ids, Vec::<String>::new());
        assert_eq!(ordering.active_ids, ["usr_d"]);
        // numbered by number, then names case-insensitive, empty name falls back to id
        assert_eq!(ordering.offline_ids, ["usr_c", "usr_a", "usr_b", "usr_e"]);
    }

    #[test]
    fn ties_break_on_user_id() {
        let a = record("usr_b", "Same", None);
        let b = record("usr_a", "same", None);
        let ordering = build_ordering([
            ("usr_b", &a, PresenceView::Offline),
            ("usr_a", &b, PresenceView::Offline),
        ]);
        assert_eq!(ordering.offline_ids, ["usr_a", "usr_b"]);
    }

    #[test]
    fn names_match_browser_locale_compare() {
        // Expected order taken from V8's `localeCompare` on the lowercased names.
        let names = [
            "zoe", "Émile", "eve", "_dash", "Ärger", "aaron", "Ölaf", "oscar", "1player", "Ünal",
            "ugo",
        ];
        let records: Vec<_> = names
            .iter()
            .enumerate()
            .map(|(index, name)| record(&format!("usr_{index:02}"), name, None))
            .collect();
        let ordering = build_ordering(
            records
                .iter()
                .map(|record| (record.id.as_str(), record, PresenceView::Offline)),
        );
        let sorted: Vec<&str> = ordering
            .offline_ids
            .iter()
            .map(|id| names[id[4..].parse::<usize>().unwrap()])
            .collect();
        assert_eq!(
            sorted,
            [
                "_dash", "1player", "aaron", "Ärger", "Émile", "eve", "Ölaf", "oscar", "ugo",
                "Ünal", "zoe",
            ]
        );
    }

    #[test]
    fn friend_number_accepts_numeric_strings() {
        let a = record("usr_a", "b", None);
        let mut b = record("usr_b", "a", None);
        b.extra.insert("friendNumber".into(), json!("7"));
        let ordering = build_ordering([
            ("usr_a", &a, PresenceView::Offline),
            ("usr_b", &b, PresenceView::Offline),
        ]);
        assert_eq!(ordering.offline_ids, ["usr_b", "usr_a"]);
    }
}
