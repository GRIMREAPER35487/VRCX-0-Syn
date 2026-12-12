//! The notification center drawer's data rules, without any drawing: the
//! store's `categories` (`buildNotificationDerivedState`), the lifecycle
//! grouping and ordering (`notificationDrawerBuckets.ts`), the folding that
//! gathers unseen rows across gaps (`foldNotifications`) and the queue-ready
//! countdown (`notificationDrawerRowUtils.ts`).

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use vrcx_0_native_kit::dates::parse_date;

use super::model::{self, Bucket, Fold, Row};

/// `RECENT_WINDOW_MS`: the drawer shows the past 24 hours.
pub const RECENT_WINDOW_MS: i64 = 86_400_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Category {
    Friend,
    Group,
    Other,
}

/// `getNotificationCategory`.
fn category(kind: &str) -> Category {
    if kind.is_empty() {
        return Category::Other;
    }
    if matches!(
        kind,
        "friendRequest"
            | "ignoredFriendRequest"
            | "invite"
            | "requestInvite"
            | "inviteResponse"
            | "requestInviteResponse"
            | "boop"
    ) {
        return Category::Friend;
    }
    if matches!(kind, "groupChange" | "event.announcement")
        || kind.starts_with("group.")
        || kind.starts_with("moderation.")
    {
        return Category::Group;
    }
    Category::Other
}

/// `isReadPendingAction` (`DRAWER_HIDDEN_WHEN_READ_TYPES`).
fn read_pending_action(row: &Row) -> bool {
    row.seen
        && matches!(
            row.r#type.as_str(),
            "friendRequest" | "invite" | "requestInvite" | "boop" | "group.invite"
        )
}

/// `isRecentNotification`.
fn is_recent(row: &Row, cutoff: i64) -> bool {
    !model::is_expired(row) && model::timestamp_ms(row) > cutoff
}

/// One drawer row: the index into the loaded rows and whether it is unseen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub ix: usize,
    pub unseen: bool,
}

/// `NotificationDrawerGroups`.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Groups {
    pub action: Vec<Entry>,
    pub activity: Vec<Entry>,
    pub system: Vec<Entry>,
}

impl Groups {
    pub fn get(&self, bucket: Bucket) -> &[Entry] {
        match bucket {
            Bucket::Action => &self.action,
            Bucket::Activity => &self.activity,
            Bucket::System => &self.system,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.action.is_empty() && self.activity.is_empty() && self.system.is_empty()
    }
}

/// `NOTIFICATION_LIFECYCLE_ORDER`.
pub const ORDER: [Bucket; 3] = [Bucket::Action, Bucket::Activity, Bucket::System];

/// A seen row in the drawer's recent list: within the past day, not a
/// handled action and not cleared from the drawer (`drawerHiddenIds`).
fn in_recent(row: &Row, cutoff: i64, hidden: &HashSet<String>) -> bool {
    !model::is_unseen(row)
        && is_recent(row, cutoff)
        && !read_pending_action(row)
        && !(!row.id.is_empty() && hidden.contains(&row.id))
}

/// The ids of the group changes in the drawer's recent lists, which
/// `markAllVrcNotificationsSeen` clears from the drawer.
pub fn recent_group_change_ids(
    rows: &[Rc<Row>],
    hidden: &HashSet<String>,
    now_ms: i64,
) -> Vec<String> {
    let cutoff = now_ms - RECENT_WINDOW_MS;
    rows.iter()
        .filter(|row| row.r#type == "groupChange" && in_recent(row, cutoff, hidden))
        .map(|row| row.id.clone())
        .filter(|id| !id.is_empty())
        .collect()
}

/// `recentLocalCount`: the group changes still in the drawer's recent
/// lists (mark all read can clear them).
pub fn recent_local_count(rows: &[Rc<Row>], hidden: &HashSet<String>, now_ms: i64) -> usize {
    let cutoff = now_ms - RECENT_WINDOW_MS;
    rows.iter()
        .filter(|row| row.r#type == "groupChange" && in_recent(row, cutoff, hidden))
        .count()
}

/// The store's categories (friend, group, other; unseen then recent in
/// each) walked into `groupDrawerEntries`: grouped by lifecycle bucket, the
/// queue-ready notices first among the actions, newest first. Rows cleared
/// from the drawer (`hidden`) leave the recent lists.
pub fn groups(rows: &[Rc<Row>], hidden: &HashSet<String>, now_ms: i64) -> Groups {
    let cutoff = now_ms - RECENT_WINDOW_MS;
    // [category][unseen, recent]
    let mut cats: [[Vec<usize>; 2]; 3] = Default::default();
    for (ix, row) in rows.iter().enumerate() {
        let c = match category(&row.r#type) {
            Category::Friend => 0,
            Category::Group => 1,
            Category::Other => 2,
        };
        if model::is_unseen(row) {
            cats[c][0].push(ix);
            continue;
        }
        if in_recent(row, cutoff, hidden) {
            cats[c][1].push(ix);
        }
    }
    let mut out = Groups::default();
    for cat in &cats {
        for (slot, unseen) in [(0, true), (1, false)] {
            for &ix in &cat[slot] {
                let entry = Entry { ix, unseen };
                match model::lifecycle_bucket(&rows[ix].r#type) {
                    Bucket::Action => out.action.push(entry),
                    Bucket::Activity => out.activity.push(entry),
                    Bucket::System => out.system.push(entry),
                }
            }
        }
    }
    let queue_rank = |e: &Entry| usize::from(rows[e.ix].r#type != "group.queueReady");
    out.action.sort_by(|l, r| {
        queue_rank(l)
            .cmp(&queue_rank(r))
            .then(model::timestamp_ms(&rows[r.ix]).cmp(&model::timestamp_ms(&rows[l.ix])))
    });
    for list in [&mut out.activity, &mut out.system] {
        list.sort_by(|l, r| {
            model::timestamp_ms(&rows[r.ix]).cmp(&model::timestamp_ms(&rows[l.ix]))
        });
    }
    out
}

/// `foldNotifications` with `gathersAcrossGaps`: `keys` are each item's
/// `groupKey`, id and whether it gathers (an unseen row). Consecutive items
/// with one key fold into a group; gathering items join the key's run even
/// across other rows. A run of two or more becomes a group. The indexes are
/// positions in `keys`.
pub fn fold_gathering(keys: &[(String, String, bool)]) -> Vec<Fold> {
    struct Run {
        key: String,
        gathered: bool,
        items: Vec<usize>,
    }
    let mut runs: Vec<Run> = Vec::new();
    let mut gathered_runs: HashMap<String, usize> = HashMap::new();
    for (ix, (key, _, gathers)) in keys.iter().enumerate() {
        let gathered = !key.is_empty() && *gathers;
        if gathered {
            if let Some(&run) = gathered_runs.get(key) {
                runs[run].items.push(ix);
                continue;
            }
        }
        if let Some(current) = runs.last_mut() {
            if !key.is_empty() && !gathered && current.key == *key && !current.gathered {
                current.items.push(ix);
                continue;
            }
        }
        runs.push(Run {
            key: key.clone(),
            gathered,
            items: vec![ix],
        });
        if gathered {
            gathered_runs.insert(key.clone(), runs.len() - 1);
        }
    }
    runs.into_iter()
        .map(|run| {
            if !run.key.is_empty() && run.items.len() > 1 {
                Fold::Group {
                    run_key: format!("{}:{}", run.key, keys[run.items[0]].1),
                    items: run.items,
                }
            } else {
                Fold::Single(run.items[0])
            }
        })
        .collect()
}

/// `computeRemaining`: ms until `expires_at`, `None` when unset or invalid.
pub fn remaining_ms(expires_at: &str, now_ms: i64) -> Option<i64> {
    if expires_at.trim().is_empty() {
        return None;
    }
    let at = parse_date(expires_at)?.as_millisecond();
    Some((at - now_ms).max(0))
}

/// `formatCountdown`: `m:ss`.
pub fn format_countdown(ms: i64) -> String {
    let total = ms.max(0) / 1000;
    format!("{}:{:02}", total / 60, total % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(id: &str, kind: &str, created: &str) -> Rc<Row> {
        Rc::new(Row {
            id: id.into(),
            version: 2,
            created_at: created.into(),
            created_at_legacy: created.into(),
            updated_at: String::new(),
            expires_at: String::new(),
            r#type: kind.into(),
            link: String::new(),
            link_text: String::new(),
            message: String::new(),
            title: String::new(),
            image_url: String::new(),
            seen: false,
            sender_user_id: String::new(),
            sender_username: String::new(),
            receiver_user_id: String::new(),
            data: json!({}),
            responses: json!([]),
            details: json!({}),
            location: String::new(),
            expired: false,
            group_key: None,
        })
    }

    fn with(row: &Rc<Row>, f: impl FnOnce(&mut Row)) -> Rc<Row> {
        let mut next = (**row).clone();
        f(&mut next);
        Rc::new(next)
    }

    const NOW: i64 = 1_700_000_000_000;

    fn iso(ms: i64) -> String {
        chrono::DateTime::from_timestamp_millis(ms)
            .unwrap()
            .to_rfc3339()
    }

    #[test]
    fn groups_by_lifecycle_and_sorts_newest_first() {
        let rows = vec![
            row("a", "message", &iso(NOW - 1000)),
            with(&row("b", "invite", &iso(NOW - 5000)), |r| r.seen = false),
            with(&row("c", "group.queueReady", &iso(NOW - 9000)), |r| {
                r.seen = true
            }),
            with(&row("d", "friendRequest", &iso(NOW - 2000)), |r| {
                r.seen = true
            }),
            row("e", "group.announcement", &iso(NOW - 100)),
        ];
        let g = groups(&rows, &HashSet::new(), NOW);
        // `d` is a read friend request: hidden; the queue-ready notice
        // leads the actions although it is the oldest.
        let ids = |list: &[Entry]| {
            list.iter()
                .map(|e| rows[e.ix].id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&g.action), vec!["c", "b"]);
        assert_eq!(ids(&g.activity), vec!["a"]);
        assert_eq!(ids(&g.system), vec!["e"]);
        assert!(g.action[1].unseen);
        assert!(!g.action[0].unseen);
    }

    #[test]
    fn old_and_expired_rows_are_left_out() {
        let rows = vec![
            with(
                &row("old", "message", &iso(NOW - 2 * RECENT_WINDOW_MS)),
                |r| r.seen = true,
            ),
            with(&row("gone", "message", &iso(NOW - 10)), |r| {
                r.seen = true;
                r.expired = true;
            }),
        ];
        assert!(groups(&rows, &HashSet::new(), NOW).is_empty());
    }

    #[test]
    fn cleared_group_changes_leave_the_recent_lists() {
        let rows = vec![
            with(&row("g1", "groupChange", &iso(NOW - 1000)), |r| {
                r.seen = true
            }),
            with(&row("g2", "groupChange", &iso(NOW - 2000)), |r| {
                r.seen = true
            }),
            row("g3", "groupChange", &iso(NOW - 3000)),
        ];
        let none = HashSet::new();
        // The unseen one is not in a recent list.
        assert_eq!(recent_group_change_ids(&rows, &none, NOW), vec!["g1", "g2"]);
        assert_eq!(recent_local_count(&rows, &none, NOW), 2);
        let hidden: HashSet<String> = ["g1".to_string()].into();
        assert_eq!(recent_local_count(&rows, &hidden, NOW), 1);
        let shown: Vec<_> = groups(&rows, &hidden, NOW)
            .system
            .iter()
            .chain(groups(&rows, &hidden, NOW).activity.iter())
            .map(|e| rows[e.ix].id.clone())
            .collect();
        assert!(!shown.contains(&"g1".to_string()));
        assert!(shown.contains(&"g2".to_string()));
    }

    fn keyed(spec: &[(&str, &str, bool)]) -> Vec<(String, String, bool)> {
        spec.iter()
            .map(|(k, i, g)| (k.to_string(), i.to_string(), *g))
            .collect()
    }

    #[test]
    fn consecutive_keys_fold_and_singles_stay() {
        let folds = fold_gathering(&keyed(&[
            ("g", "1", false),
            ("g", "2", false),
            ("", "3", false),
            ("h", "4", false),
        ]));
        assert!(
            matches!(&folds[0], Fold::Group { run_key, items } if run_key == "g:1" && items == &[0, 1])
        );
        assert!(matches!(folds[1], Fold::Single(2)));
        assert!(matches!(folds[2], Fold::Single(3)));
    }

    #[test]
    fn unseen_rows_gather_across_gaps() {
        let folds = fold_gathering(&keyed(&[
            ("g", "1", true),
            ("x", "2", false),
            ("g", "3", true),
        ]));
        assert!(matches!(&folds[0], Fold::Group { items, .. } if items == &[0, 2]));
        assert!(matches!(folds[1], Fold::Single(1)));
        assert_eq!(folds.len(), 2);
    }

    #[test]
    fn countdown_reads_minutes_and_seconds() {
        assert_eq!(format_countdown(125_000), "2:05");
        assert_eq!(format_countdown(-5), "0:00");
        assert_eq!(remaining_ms("", NOW), None);
        assert_eq!(remaining_ms(&iso(NOW + 4_000), NOW), Some(4_000));
        assert_eq!(remaining_ms(&iso(NOW - 4_000), NOW), Some(0));
    }
}
