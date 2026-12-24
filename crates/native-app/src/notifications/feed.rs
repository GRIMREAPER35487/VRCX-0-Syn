//! What the Notification page's and the drawer's virtual lists show, without
//! any drawing: one entry per list row, with a key for
//! `VirtualListState::set_rows`, and the hold of newer rows while the page is
//! scrolled away.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::SharedString;
use vrcx_0_native_kit::dates::local_day_key;

use super::center_model::{self, Entry, Groups};
use super::model::{self, Bucket, Fold, Row};

/// `heldRef`: what was on screen when the list was scrolled away, so rows
/// that arrive meanwhile wait behind the "new notifications" pill.
pub struct Held {
    /// The filters it was taken under.
    pub key: String,
    ids: HashSet<String>,
    newest: i64,
}

impl Held {
    /// Holds the rows at `shown`.
    pub fn new(key: String, rows: &[Rc<Row>], shown: &[usize]) -> Self {
        Self {
            key,
            ids: shown.iter().map(|&i| rows[i].id.clone()).collect(),
            newest: shown
                .iter()
                .map(|&i| model::timestamp_ms(&rows[i]))
                .max()
                .unwrap_or(i64::MIN),
        }
    }

    /// Those of `next` that were held, or are older than all of them.
    pub fn filter(&self, rows: &[Rc<Row>], next: &[usize]) -> Vec<usize> {
        next.iter()
            .copied()
            .filter(|&i| {
                self.ids.contains(&rows[i].id) || model::timestamp_ms(&rows[i]) < self.newest
            })
            .collect()
    }
}

// ------------------------------------------------------------ Page

/// One row of the page's list.
#[derive(Debug, PartialEq, Eq)]
pub enum FeedEntry {
    /// A day heading, with the time of its first row.
    Day { key: SharedString, ts: i64 },
    /// A notification, by its index in the loaded rows.
    Single { key: SharedString, ix: usize },
    /// A folded group's summary.
    Summary {
        key: SharedString,
        run_key: String,
        items: Vec<usize>,
        open: bool,
    },
    /// One row of an expanded group, under its summary.
    Branch {
        key: SharedString,
        ix: usize,
        last: bool,
    },
    /// "Load more".
    More,
}

impl FeedEntry {
    pub fn key(&self) -> SharedString {
        match self {
            FeedEntry::Day { key, .. }
            | FeedEntry::Single { key, .. }
            | FeedEntry::Summary { key, .. }
            | FeedEntry::Branch { key, .. } => key.clone(),
            FeedEntry::More => "more".into(),
        }
    }
}

/// The page's rows: day sections (`groupByDay`) of the rows at `shown`, each
/// folded into groups, then "Load more" when there are older pages. Nothing
/// at all when no row is shown (the empty state).
pub fn feed_entries(
    rows: &[Rc<Row>],
    shown: &[usize],
    expanded: &HashSet<String>,
    has_older: bool,
) -> Vec<FeedEntry> {
    let mut days: Vec<(String, i64, Vec<usize>)> = Vec::new();
    for &ix in shown {
        let ts = model::timestamp_ms(&rows[ix]);
        let key = local_day_key(ts);
        match days.last_mut() {
            Some((k, _, items)) if *k == key => items.push(ix),
            _ => days.push((key, ts, vec![ix])),
        }
    }

    let mut out = Vec::new();
    // A day can come back when the rows are not in time order.
    let mut seen_days: HashMap<String, usize> = HashMap::new();
    for (day, ts, indexes) in days {
        let nth = seen_days.entry(day.clone()).or_default();
        out.push(FeedEntry::Day {
            key: format!("day:{day}:{nth}").into(),
            ts,
        });
        *nth += 1;
        for fold in model::fold(rows, &indexes) {
            match fold {
                Fold::Single(ix) => out.push(FeedEntry::Single {
                    key: format!("row:{}", rows[ix].id).into(),
                    ix,
                }),
                Fold::Group { run_key, items } => {
                    let open = expanded.contains(&run_key);
                    let branch = if open { items.clone() } else { Vec::new() };
                    out.push(FeedEntry::Summary {
                        key: format!("group:{run_key}").into(),
                        run_key,
                        items,
                        open,
                    });
                    let count = branch.len();
                    out.extend(branch.into_iter().enumerate().map(|(n, ix)| {
                        let last = n + 1 == count;
                        FeedEntry::Branch {
                            key: format!("branch:{}:{last}", rows[ix].id).into(),
                            ix,
                            last,
                        }
                    }));
                }
            }
        }
    }
    if has_older && !out.is_empty() {
        out.push(FeedEntry::More);
    }
    out
}

// ------------------------------------------------------------ Drawer

/// One row of the drawer's list.
#[derive(Debug, PartialEq, Eq)]
pub enum DrawerEntry {
    Empty,
    /// A lifecycle section's title and count.
    Header {
        bucket: Bucket,
        count: usize,
    },
    Single {
        key: SharedString,
        ix: usize,
        unseen: bool,
        border: bool,
    },
    /// A folded group's summary; `items` index the loaded rows.
    Summary {
        key: SharedString,
        run_key: String,
        items: Vec<usize>,
        unseen: bool,
        open: bool,
    },
    /// One row of an expanded group; the last carries the group's border.
    Branch {
        key: SharedString,
        ix: usize,
        unseen: bool,
        last: bool,
    },
    /// The space under a section (`mb-2`).
    Gap(Bucket),
    ViewMore,
}

impl DrawerEntry {
    pub fn key(&self) -> SharedString {
        match self {
            DrawerEntry::Empty => "empty".into(),
            DrawerEntry::Header { bucket, .. } => format!("header:{bucket:?}").into(),
            DrawerEntry::Single { key, .. }
            | DrawerEntry::Summary { key, .. }
            | DrawerEntry::Branch { key, .. } => key.clone(),
            DrawerEntry::Gap(bucket) => format!("gap:{bucket:?}").into(),
            DrawerEntry::ViewMore => "view-more".into(),
        }
    }
}

/// The drawer's rows (`NotificationDrawerList`): each non-empty section's
/// header, its rows and groups, and a gap; then "View more".
pub fn drawer_entries(
    rows: &[Rc<Row>],
    groups: &Groups,
    expanded: &HashSet<String>,
) -> Vec<DrawerEntry> {
    let mut out = Vec::new();
    if groups.is_empty() {
        out.push(DrawerEntry::Empty);
    }
    for bucket in center_model::ORDER {
        let entries = groups.get(bucket);
        if entries.is_empty() {
            continue;
        }
        out.push(DrawerEntry::Header {
            bucket,
            count: entries.len(),
        });
        let keys: Vec<(String, String, bool)> = entries
            .iter()
            .map(|e| {
                let row = &rows[e.ix];
                (
                    row.group_key.clone().unwrap_or_default(),
                    row.id.clone(),
                    e.unseen,
                )
            })
            .collect();
        let folds = center_model::fold_gathering(&keys);
        let count = folds.len();
        for (n, fold) in folds.into_iter().enumerate() {
            match fold {
                Fold::Single(pos) => {
                    let Entry { ix, unseen } = entries[pos];
                    out.push(DrawerEntry::Single {
                        key: format!("row:{bucket:?}:{}", rows[ix].id).into(),
                        ix,
                        unseen,
                        border: n + 1 < count,
                    });
                }
                Fold::Group { run_key, items } => {
                    let open = expanded.contains(&run_key);
                    out.push(DrawerEntry::Summary {
                        key: format!("group:{bucket:?}:{run_key}").into(),
                        run_key,
                        items: items.iter().map(|&pos| entries[pos].ix).collect(),
                        unseen: items.iter().any(|&pos| entries[pos].unseen),
                        open,
                    });
                    if !open {
                        continue;
                    }
                    let len = items.len();
                    out.extend(items.iter().enumerate().map(|(i, &pos)| {
                        let Entry { ix, unseen } = entries[pos];
                        let last = i + 1 == len;
                        DrawerEntry::Branch {
                            key: format!("branch:{bucket:?}:{}:{last}", rows[ix].id).into(),
                            ix,
                            unseen,
                            last,
                        }
                    }));
                }
            }
        }
        out.push(DrawerEntry::Gap(bucket));
    }
    out.push(DrawerEntry::ViewMore);
    out
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::json;

    /// Noon UTC, days apart, so the local day is apart in any zone.
    pub const NOON: i64 = 1_700_049_600_000;
    const DAY: i64 = 86_400_000;

    pub fn row(id: &str, at: i64, group: Option<&str>) -> Rc<Row> {
        Rc::new(Row {
            id: id.into(),
            version: 2,
            created_at: at.to_string(),
            created_at_legacy: String::new(),
            updated_at: String::new(),
            expires_at: String::new(),
            r#type: "message".into(),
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
            group_key: group.map(str::to_string),
        })
    }

    fn rows() -> Vec<Rc<Row>> {
        vec![
            row("a", NOON, Some("g")),
            row("b", NOON - 1000, Some("g")),
            row("c", NOON - 3 * DAY, None),
        ]
    }

    fn keys(entries: &[FeedEntry]) -> Vec<String> {
        entries.iter().map(|e| e.key().to_string()).collect()
    }

    #[test]
    fn days_head_their_rows_and_groups_stay_folded() {
        let rows = rows();
        let entries = feed_entries(&rows, &[0, 1, 2], &HashSet::new(), false);
        assert_eq!(entries.len(), 4);
        assert!(matches!(entries[0], FeedEntry::Day { ts: NOON, .. }));
        assert!(
            matches!(&entries[1], FeedEntry::Summary { items, open: false, .. } if items == &[0, 1])
        );
        assert!(matches!(entries[2], FeedEntry::Day { .. }));
        assert!(matches!(entries[3], FeedEntry::Single { ix: 2, .. }));
    }

    #[test]
    fn expanded_groups_add_their_branch_and_older_pages_a_footer() {
        let rows = rows();
        let open: HashSet<String> = ["g:a".to_string()].into();
        let entries = feed_entries(&rows, &[0, 1, 2], &open, true);
        assert_eq!(entries.len(), 7);
        assert!(matches!(
            entries[2],
            FeedEntry::Branch {
                ix: 0,
                last: false,
                ..
            }
        ));
        assert!(matches!(
            entries[3],
            FeedEntry::Branch {
                ix: 1,
                last: true,
                ..
            }
        ));
        assert_eq!(entries[6], FeedEntry::More);
        let unique: HashSet<String> = keys(&entries).into_iter().collect();
        assert_eq!(unique.len(), entries.len());
    }

    #[test]
    fn no_rows_is_empty_even_with_older_pages() {
        assert!(feed_entries(&rows(), &[], &HashSet::new(), true).is_empty());
    }

    #[test]
    fn a_day_that_comes_back_keeps_its_own_key() {
        let rows = vec![
            row("a", NOON, None),
            row("b", NOON - 3 * DAY, None),
            row("c", NOON, None),
        ];
        let entries = feed_entries(&rows, &[0, 1, 2], &HashSet::new(), false);
        let unique: HashSet<String> = keys(&entries).into_iter().collect();
        assert_eq!(unique.len(), 6);
    }

    #[test]
    fn newer_rows_wait_while_older_ones_join() {
        let rows = vec![
            row("new", NOON + 1000, None),
            row("held", NOON, None),
            row("older", NOON - 1000, None),
        ];
        let held = Held::new("k".into(), &rows, &[1]);
        assert_eq!(held.filter(&rows, &[0, 1, 2]), vec![1, 2]);
        // Nothing held: everything waits.
        let none = Held::new("k".into(), &rows, &[]);
        assert!(none.filter(&rows, &[0, 1, 2]).is_empty());
    }

    #[test]
    fn the_drawer_has_sections_borders_and_branches() {
        let rows = rows();
        let groups = Groups {
            activity: vec![
                Entry {
                    ix: 0,
                    unseen: true,
                },
                Entry {
                    ix: 1,
                    unseen: false,
                },
                Entry {
                    ix: 2,
                    unseen: false,
                },
            ],
            ..Groups::default()
        };
        let open: HashSet<String> = ["g:a".to_string()].into();
        let entries = drawer_entries(&rows, &groups, &open);
        // Whether `a` (gathering) and `b` fold is `fold_gathering`'s rule:
        // the section is framed either way.
        assert!(matches!(entries[0], DrawerEntry::Header { count: 3, .. }));
        assert_eq!(
            entries[entries.len() - 2],
            DrawerEntry::Gap(Bucket::Activity)
        );
        assert_eq!(entries[entries.len() - 1], DrawerEntry::ViewMore);
        assert!(matches!(
            entries[entries.len() - 3],
            DrawerEntry::Single { border: false, .. }
        ));
        assert_eq!(
            drawer_entries(&rows, &Groups::default(), &open),
            vec![DrawerEntry::Empty, DrawerEntry::ViewMore]
        );
    }
}
