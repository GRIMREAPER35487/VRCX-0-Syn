//! The page's data logic, with no UI: `instanceHistoryController.ts`
//! (`filterAndSortInstanceHistoryRows`), `instanceHistoryDateRange.ts`,
//! `instanceHistoryDayMode.ts` and `instance-activity/instanceActivityRows.ts`.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use chrono::{Local, NaiveDate, NaiveDateTime, TimeZone};

use crate::dialogs::instance_history::rows::{matches_search, ms_of, InstanceRow};
use crate::roster::Place;

pub const MINUTE_MS: f64 = 60_000.;
pub const HOUR_MS: f64 = 3_600_000.;
pub const DAY_MS: f64 = 86_400_000.;
/// `INSTANCE_HISTORY_DEFAULT_DAYS`.
const DEFAULT_DAYS: f64 = 30.;

/// `InstanceHistoryMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Search,
    Day,
}

/// `InstanceHistorySortKey`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKey {
    Date,
    Location,
    Duration,
}

// ---------------------------------------------------------------- Local time

/// A local wall time as epoch milliseconds (`new Date(y, m, d, ...)`).
pub fn naive_to_ms(time: NaiveDateTime) -> f64 {
    first_valid_ms(time, |t| {
        Local
            .from_local_datetime(&t)
            .earliest()
            .map(|t| t.timestamp_millis())
    })
    .map(|ms| ms as f64)
    .unwrap_or(0.)
}

/// `resolve`'s answer for `time`, or for the first quarter hour after it
/// that exists: a clock change can skip a wall time (midnight in Chile,
/// Lebanon or Cuba).
fn first_valid_ms(
    time: NaiveDateTime,
    resolve: impl Fn(NaiveDateTime) -> Option<i64>,
) -> Option<i64> {
    // Two days: one zone once skipped a whole day.
    (0..=2 * 24 * 4).find_map(|quarter| resolve(time + chrono::Duration::minutes(15 * quarter)))
}

/// Epoch milliseconds as a local wall time.
pub fn ms_to_naive(ms: f64) -> NaiveDateTime {
    Local
        .timestamp_millis_opt(ms as i64)
        .single()
        .map(|t| t.naive_local())
        .unwrap_or_default()
}

/// `toISOString()`.
pub fn iso_of(ms: f64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms as i64)
        .map(|t| t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
        .unwrap_or_default()
}

fn parse_day(key: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(key.trim(), "%Y-%m-%d").ok()
}

/// `getLocalDayBounds`: the day's first and last millisecond.
pub fn day_bounds(day: &str) -> Option<(f64, f64)> {
    let date = parse_day(day)?;
    let start = naive_to_ms(date.and_hms_milli_opt(0, 0, 0, 0)?);
    let end = naive_to_ms(date.and_hms_milli_opt(23, 59, 59, 999)?);
    Some((start, end))
}

// ---------------------------------------------------------------- Date range

/// `DateTimeRangeValue` in epoch milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Range {
    pub from: Option<f64>,
    pub to: Option<f64>,
}

impl Range {
    /// `isEmptyInstanceHistoryDateRange`.
    pub fn is_empty(&self) -> bool {
        self.from.is_none() && self.to.is_none()
    }
}

/// `InstanceHistoryDateRangeSource`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    None,
    Default,
    Unbounded,
    User,
}

/// `InstanceHistoryDateRangeState`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RangeState {
    pub range: Range,
    pub source: Source,
}

impl RangeState {
    /// The page's first state.
    pub fn none() -> Self {
        Self {
            range: Range::default(),
            source: Source::None,
        }
    }
}

/// `buildDefaultInstanceHistoryDateRange`: the last 30 days.
pub fn default_range(now: f64) -> Range {
    Range {
        from: Some(now - DEFAULT_DAYS * DAY_MS),
        to: Some(now),
    }
}

/// `buildLocalDayInstanceHistoryDateRange`.
pub fn local_day_range(day: &str) -> Range {
    match day_bounds(day) {
        Some((from, to)) => Range {
            from: Some(from),
            to: Some(to),
        },
        None => Range::default(),
    }
}

/// `resolveClearedInstanceHistoryDateRange`.
pub fn resolve_cleared(is_day: bool, is_self: bool, now: f64) -> RangeState {
    if is_day {
        return RangeState::none();
    }
    if is_self {
        return RangeState {
            range: default_range(now),
            source: Source::Default,
        };
    }
    RangeState {
        range: Range::default(),
        source: Source::Unbounded,
    }
}

/// `resolveScopedInstanceHistoryDateRange`.
pub fn resolve_scoped(is_day: bool, is_self: bool, state: RangeState, now: f64) -> RangeState {
    if is_day || state.source == Source::User {
        return state;
    }
    if is_self {
        return if state.source == Source::Default {
            state
        } else {
            RangeState {
                range: default_range(now),
                source: Source::Default,
            }
        };
    }
    if state.source == Source::Unbounded {
        state
    } else {
        RangeState {
            range: Range::default(),
            source: Source::Unbounded,
        }
    }
}

/// `refreshDefaultInstanceHistoryDateRange`.
pub fn refresh_default(state: RangeState, now: f64) -> RangeState {
    if state.source != Source::Default {
        return state;
    }
    RangeState {
        range: default_range(now),
        source: Source::Default,
    }
}

// ---------------------------------------------------------------- History rows

/// One `InstanceHistoryEntryOutput` (`getPreviousInstancesByUserId`),
/// held as the dialog's `InstanceRow` so its details panel, search and
/// duration text apply as they are.
#[derive(Clone, Debug)]
pub struct HistoryRow {
    /// The row's identity while loaded (the web compares the objects).
    pub uid: u64,
    pub base: InstanceRow,
    /// `events`: the game log rows the visit groups.
    pub events: Vec<i64>,
    /// `last_ts`: when the visit ended (ms), 0 when unknown.
    pub last_ts: i64,
}

impl HistoryRow {
    pub fn location(&self) -> String {
        self.base.location()
    }

    /// `createdTime`.
    pub fn created_ms(&self) -> f64 {
        self.base.created_ms()
    }

    /// `rowDurationValue`.
    pub fn duration_ms(&self) -> f64 {
        self.base.duration_ms()
    }

    /// `previousInstanceLeaveMs`.
    pub fn leave_ms(&self) -> f64 {
        if self.last_ts > 0 {
            self.last_ts as f64
        } else {
            self.created_ms()
        }
    }

    /// `previousInstanceJoinMs`.
    pub fn join_ms(&self) -> f64 {
        self.leave_ms() - self.duration_ms()
    }

    /// `rowInstanceText`.
    fn instance_text(&self) -> String {
        [
            self.base.world_name.as_str(),
            self.base.group_name.as_str(),
            self.base.location.as_str(),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
    }
}

/// `dateRangeContains`.
fn range_contains(row: &HistoryRow, range: Range) -> bool {
    if range.is_empty() {
        return true;
    }
    let value = row.created_ms();
    value != 0.
        && !range.from.is_some_and(|from| value < from)
        && !range.to.is_some_and(|to| value > to)
}

/// What the filtered and sorted Search rows are built from.
#[derive(Clone, Debug, PartialEq)]
pub struct FilterKey {
    pub rows_rev: u64,
    /// Trimmed.
    pub query: String,
    pub range: Range,
    pub sort_key: SortKey,
    pub desc: bool,
}

/// `filterAndSortInstanceHistoryRows`, with `sortPreviousInstanceRows`.
pub fn filter_and_sort(
    rows: &[HistoryRow],
    query: &str,
    range: Range,
    sort_key: SortKey,
    desc: bool,
) -> Vec<HistoryRow> {
    let query = query.trim();
    // Each row's sort value once: the text, the number, then the date.
    let mut out: Vec<_> = rows
        .iter()
        .filter(|row| range_contains(row, range))
        .filter(|row| query.is_empty() || matches_search(&row.base, query, ""))
        .map(|row| {
            let (text, number) = match sort_key {
                SortKey::Duration => (String::new(), row.duration_ms()),
                SortKey::Location => (row.instance_text(), 0.),
                SortKey::Date => (String::new(), 0.),
            };
            ((text, number, row.created_ms()), row)
        })
        .collect();
    out.sort_by(|(left, _), (right, _)| {
        let result = left
            .0
            .cmp(&right.0)
            .then_with(|| left.1.total_cmp(&right.1))
            .then_with(|| left.2.total_cmp(&right.2));
        if desc {
            result.reverse()
        } else {
            result
        }
    });
    out.into_iter().map(|(_, row)| row.clone()).collect()
}

// ---------------------------------------------------------------- Day mode

/// `toLocalDayKey` of an instant.
pub fn day_key_of(ms: f64) -> String {
    vrcx_0_native_kit::dates::local_day_key(ms)
}

/// `buildAvailableInstanceHistoryDays`: newest first.
pub fn available_days(rows: &[HistoryRow]) -> Vec<String> {
    let mut days: Vec<String> = rows
        .iter()
        .map(|row| day_key_of(row.leave_ms()))
        .filter(|d| !d.is_empty())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    days.sort_by(|a, b| b.cmp(a));
    days
}

/// `selectDefaultInstanceHistoryDay`.
pub fn select_default_day(selected: &str, days: &[String]) -> String {
    if !selected.is_empty() && days.iter().any(|d| d == selected) {
        return selected.to_string();
    }
    days.first()
        .cloned()
        .unwrap_or_else(|| selected.to_string())
}

/// `filterPreviousInstanceRowsForDay`: the day's visits, last left first.
pub fn rows_for_day(rows: &[HistoryRow], day: &str) -> Vec<HistoryRow> {
    if day.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<HistoryRow> = rows
        .iter()
        .filter(|row| day_key_of(row.leave_ms()) == day)
        .cloned()
        .collect();
    out.sort_by(|a, b| b.leave_ms().total_cmp(&a.leave_ms()));
    out
}

/// `findPreviousInstanceRowForVisit`.
pub fn row_for_visit(rows: &[HistoryRow], location: &str, left_at: f64) -> Option<HistoryRow> {
    let mut best: Option<&HistoryRow> = None;
    let mut best_distance = f64::INFINITY;
    for row in rows {
        if row.location() != location {
            continue;
        }
        let distance = (row.leave_ms() - left_at).abs();
        if distance < best_distance {
            best = Some(row);
            best_distance = distance;
        }
    }
    best.cloned()
}

/// `matchByLocationAndJoin`: the item at `location` whose join is nearest.
fn nearest_join<T>(
    items: &[T],
    location: &str,
    target: f64,
    get_location: impl Fn(&T) -> String,
    get_join: impl Fn(&T) -> f64,
) -> Option<usize> {
    if location.is_empty() || !target.is_finite() {
        return None;
    }
    let mut best = None;
    let mut best_delta = f64::INFINITY;
    for (index, item) in items.iter().enumerate() {
        if get_location(item) != location {
            continue;
        }
        let join = get_join(item);
        if !join.is_finite() {
            continue;
        }
        let delta = (join - target).abs();
        if delta < best_delta {
            best_delta = delta;
            best = Some(index);
        }
    }
    best
}

/// `findPreviousInstanceRowForActivityRow`.
pub fn row_for_activity(activity: &ChartRow, rows: &[HistoryRow]) -> Option<HistoryRow> {
    nearest_join(
        rows,
        &activity.location,
        activity.join_ms,
        |row| row.location(),
        |row| row.join_ms(),
    )
    .map(|i| rows[i].clone())
}

/// `findActivityRowForPreviousInstanceRow`.
pub fn activity_for_row<'a>(row: &HistoryRow, rows: &'a [ChartRow]) -> Option<&'a ChartRow> {
    nearest_join(
        rows,
        &row.location(),
        row.join_ms(),
        |activity| activity.location.clone(),
        |activity| activity.join_ms,
    )
    .map(|i| &rows[i])
}

/// `activityRowKey`.
pub fn activity_row_key(row: &ChartRow) -> String {
    if !row.location.is_empty() && row.join_ms.is_finite() && row.join_ms > 0. {
        format!("{}:{}", row.location, row.join_ms)
    } else {
        String::new()
    }
}

// ---------------------------------------------------------------- Activity

/// What the Day chart and online time are built from.
pub struct ChartInputs<'a, F> {
    /// Also stands for the world names, which are only replaced with the
    /// activity rows.
    pub activity_rev: u64,
    pub day: &'a str,
    pub user: &'a str,
    /// The names looked up for worlds the database lacks.
    pub extra_worlds: &'a [(String, String)],
    pub solo_visible: bool,
    pub no_friend_visible: bool,
    pub collapsed: bool,
    /// The friends by id; only who they are matters.
    pub friends: &'a HashMap<String, F>,
    pub favorites: &'a HashSet<String>,
}

/// The last chart built, with its inputs.
pub struct ChartCache {
    activity_rev: u64,
    day: String,
    user: String,
    extra_worlds: Vec<(String, String)>,
    solo_visible: bool,
    no_friend_visible: bool,
    collapsed: bool,
    friends: HashSet<String>,
    favorites: HashSet<String>,
    pub rows: Rc<Vec<ChartRow>>,
    pub total: f64,
}

impl ChartCache {
    pub fn new<F>(inputs: &ChartInputs<F>, rows: Vec<ChartRow>, total: f64) -> Self {
        Self {
            activity_rev: inputs.activity_rev,
            day: inputs.day.to_string(),
            user: inputs.user.to_string(),
            extra_worlds: inputs.extra_worlds.to_vec(),
            solo_visible: inputs.solo_visible,
            no_friend_visible: inputs.no_friend_visible,
            collapsed: inputs.collapsed,
            friends: inputs.friends.keys().cloned().collect(),
            favorites: inputs.favorites.clone(),
            rows: Rc::new(rows),
            total,
        }
    }

    /// Whether the chart still answers `inputs`; compares without copying.
    pub fn matches<F>(&self, inputs: &ChartInputs<F>) -> bool {
        self.activity_rev == inputs.activity_rev
            && self.day == inputs.day
            && self.user == inputs.user
            && self.extra_worlds == inputs.extra_worlds
            && self.solo_visible == inputs.solo_visible
            && self.no_friend_visible == inputs.no_friend_visible
            && self.collapsed == inputs.collapsed
            && self.friends.len() == inputs.friends.len()
            && self
                .friends
                .iter()
                .all(|id| inputs.friends.contains_key(id))
            && self.favorites == *inputs.favorites
    }
}

/// An `InstanceActivityRow` (`getInstanceActivityRows`).
#[derive(Clone, Debug, Default)]
pub struct ActivityRaw {
    pub created_at: String,
    pub location: String,
    pub user_id: String,
    pub time: i64,
}

/// `InstanceActivityChartRow`.
#[derive(Clone, Debug)]
pub struct ChartRow {
    pub location: String,
    pub world_name: String,
    pub instance_name: String,
    pub access_type_name: String,
    pub join_ms: f64,
    pub leave_ms: f64,
    pub visible_start_ms: f64,
    pub visible_duration_ms: f64,
    pub activity_key: String,
}

/// `InstanceActivityDetailRow`, the parts the grouping reads.
#[derive(Clone, Debug)]
pub struct DetailRow {
    pub user_id: String,
    pub location: String,
    pub join_ms: f64,
    pub leave_ms: f64,
    pub is_friend: bool,
}

pub type DetailGroup = Vec<DetailRow>;

/// `getActivityDetailKey`.
fn activity_detail_key(location: &str, join_ms: f64) -> String {
    format!(
        "{}:{}",
        location,
        if join_ms.is_finite() { join_ms } else { 0. }
    )
}

/// `isValidActivityLocation`.
fn is_valid_location(location: &str) -> bool {
    let location = location.trim();
    !location.is_empty() && !Place::parse(location).is_traveling
}

/// `getDetailGroupKeys`.
pub fn group_keys(group: &DetailGroup, current_user: &str) -> Vec<String> {
    let mine: Vec<&DetailRow> = group.iter().filter(|e| e.user_id == current_user).collect();
    let entries: Vec<&DetailRow> = if mine.is_empty() {
        group.first().into_iter().collect()
    } else {
        mine
    };
    entries
        .iter()
        .map(|e| activity_detail_key(&e.location, e.join_ms))
        .collect()
}

/// `buildChartRows`: `worlds` maps a world id to its name.
pub fn build_chart_rows(
    raw: &[ActivityRaw],
    selected_day: &str,
    current_user: &str,
    worlds: &HashMap<String, String>,
) -> Vec<ChartRow> {
    let Some((start_ms, end_ms)) = day_bounds(selected_day) else {
        return Vec::new();
    };
    let mut rows: Vec<ChartRow> = raw
        .iter()
        .filter(|row| row.user_id == current_user)
        .filter(|row| is_valid_location(&row.location))
        .map(|row| {
            let duration = (row.time as f64).max(0.);
            let leave_ms = ms_of(&row.created_at);
            let join_ms = (leave_ms - duration).max(0.);
            let place = Place::parse(&row.location);
            let world_name = worlds.get(&place.world_id).cloned().unwrap_or_default();
            let visible_start = join_ms.max(start_ms);
            let visible_end = leave_ms.min(end_ms);
            ChartRow {
                location: row.location.clone(),
                world_name,
                instance_name: place.instance_name,
                access_type_name: place.access_type_name,
                join_ms,
                leave_ms,
                visible_start_ms: visible_start,
                visible_duration_ms: (visible_end - visible_start).max(0.),
                activity_key: activity_detail_key(&row.location, join_ms),
            }
        })
        .collect();
    rows.sort_by(|a, b| a.join_ms.total_cmp(&b.join_ms));
    rows
}

/// `doIntervalsOverlap`.
fn overlaps(left: &DetailRow, right: &DetailRow) -> bool {
    !(left.leave_ms < right.join_ms || right.leave_ms < left.join_ms)
}

/// `splitDetailGroupsByCurrentUserOverlap`.
fn split_groups(groups: Vec<DetailGroup>, current_user: &str) -> Vec<DetailGroup> {
    let mut result: Vec<DetailGroup> = Vec::new();
    for group in groups {
        let mine = group.iter().filter(|e| e.user_id == current_user).count();
        if mine <= 1 {
            result.push(group);
            continue;
        }
        let n = group.len();
        let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); n];
        for left in 0..n {
            for right in left + 1..n {
                if overlaps(&group[left], &group[right]) {
                    adjacency[left].push(right);
                    adjacency[right].push(left);
                }
            }
        }
        let mut visited = vec![false; n];
        for index in 0..n {
            if visited[index] {
                continue;
            }
            let mut stack = vec![index];
            let mut component: Vec<DetailRow> = Vec::new();
            visited[index] = true;
            while let Some(current) = stack.pop() {
                component.push(group[current].clone());
                for &next in &adjacency[current] {
                    if !visited[next] {
                        visited[next] = true;
                        stack.push(next);
                    }
                }
            }
            component.sort_by(|a, b| a.join_ms.total_cmp(&b.join_ms));
            result.push(component);
        }
    }
    result.sort_by(|a, b| {
        let left = a.first().map_or(0., |e| e.join_ms);
        let right = b.first().map_or(0., |e| e.join_ms);
        left.total_cmp(&right)
    });
    result
}

/// `buildDetailGroups`: who shared each of your instances.
pub fn build_detail_groups(
    raw: &[ActivityRaw],
    chart: &[ChartRow],
    current_user: &str,
    friends: &HashSet<String>,
    favorites: &HashSet<String>,
) -> Vec<DetailGroup> {
    let locations: HashSet<&str> = chart
        .iter()
        .map(|r| r.location.as_str())
        .filter(|l| !l.is_empty())
        .collect();
    if current_user.is_empty() || locations.is_empty() {
        return Vec::new();
    }
    let mut by_location: Vec<(String, DetailGroup)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for row in raw {
        if !locations.contains(row.location.as_str()) {
            continue;
        }
        let duration = (row.time as f64).max(0.);
        let leave_ms = ms_of(&row.created_at);
        let join_ms = (leave_ms - duration).max(0.);
        let is_current = row.user_id == current_user;
        let entry = DetailRow {
            user_id: row.user_id.clone(),
            location: row.location.clone(),
            join_ms,
            leave_ms,
            is_friend: !is_current
                && (friends.contains(&row.user_id) || favorites.contains(&row.user_id)),
        };
        let slot = *index.entry(row.location.clone()).or_insert_with(|| {
            by_location.push((row.location.clone(), Vec::new()));
            by_location.len() - 1
        });
        by_location[slot].1.push(entry);
    }
    let groups: Vec<DetailGroup> = by_location
        .into_iter()
        .map(|(_, mut group)| {
            group.sort_by(|left, right| {
                if (left.join_ms - right.join_ms).abs() < 3000. {
                    left.leave_ms.total_cmp(&right.leave_ms)
                } else {
                    left.join_ms.total_cmp(&right.join_ms)
                }
            });
            group
        })
        .filter(|group| group.iter().any(|e| e.user_id == current_user))
        .collect();
    split_groups(groups, current_user)
}

/// `filterDetailGroups`.
pub fn filter_groups(
    groups: &[DetailGroup],
    solo_visible: bool,
    no_friend_visible: bool,
) -> Vec<&DetailGroup> {
    groups
        .iter()
        .filter(|group| {
            if !solo_visible && group.len() <= 1 {
                return false;
            }
            if !no_friend_visible && group.len() > 1 && !group.iter().any(|e| e.is_friend) {
                return false;
            }
            true
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(uid: u64, created_at: &str, location: &str, time: i64) -> HistoryRow {
        HistoryRow {
            uid,
            base: InstanceRow {
                created_at: created_at.into(),
                location: location.into(),
                time,
                ..InstanceRow::default()
            },
            events: vec![1],
            last_ts: 0,
        }
    }

    #[test]
    fn a_skipped_wall_time_falls_forward() {
        let day = NaiveDate::from_ymd_opt(2024, 9, 8).unwrap();
        let midnight = day.and_hms_opt(0, 0, 0).unwrap();
        let one = day.and_hms_opt(1, 0, 0).unwrap();
        let resolve = |t: NaiveDateTime| (t >= one).then(|| t.and_utc().timestamp_millis());
        assert_eq!(
            first_valid_ms(midnight, resolve),
            Some(one.and_utc().timestamp_millis())
        );
        assert_eq!(first_valid_ms(midnight, |_| None), None);
    }

    #[test]
    fn scoped_range_follows_scope() {
        let now = 1_000. * DAY_MS;
        let state = resolve_scoped(false, true, RangeState::none(), now);
        assert_eq!(state.source, Source::Default);
        assert_eq!(state.range.from, Some(now - 30. * DAY_MS));
        let other = resolve_scoped(false, false, state, now);
        assert_eq!(other.source, Source::Unbounded);
        assert!(other.range.is_empty());
        let user = RangeState {
            range: Range::default(),
            source: Source::User,
        };
        assert_eq!(resolve_scoped(false, true, user, now), user);
        assert_eq!(resolve_cleared(true, true, now), RangeState::none());
    }

    #[test]
    fn filter_sorts_newest_first() {
        let rows = vec![
            row(1, "2026-01-01T00:00:00Z", "wrld_a:1", 10),
            row(2, "2026-01-03T00:00:00Z", "wrld_b:1", 5),
        ];
        let out = filter_and_sort(&rows, "", Range::default(), SortKey::Date, true);
        assert_eq!(out[0].uid, 2);
        let out = filter_and_sort(&rows, "wrld_a", Range::default(), SortKey::Date, true);
        assert_eq!(out.len(), 1);
        let out = filter_and_sort(&rows, "", Range::default(), SortKey::Duration, false);
        assert_eq!(out[0].uid, 2);
    }

    /// The sort as it was before the values were computed once per row.
    fn reference_sort(rows: &[HistoryRow], sort_key: SortKey, desc: bool) -> Vec<u64> {
        let mut out = rows.to_vec();
        out.sort_by(|left, right| {
            let mut result = match sort_key {
                SortKey::Duration => left.duration_ms().total_cmp(&right.duration_ms()),
                SortKey::Location => left.instance_text().cmp(&right.instance_text()),
                SortKey::Date => left.created_ms().total_cmp(&right.created_ms()),
            };
            if result.is_eq() && sort_key != SortKey::Date {
                result = left.created_ms().total_cmp(&right.created_ms());
            }
            if desc {
                result.reverse()
            } else {
                result
            }
        });
        out.iter().map(|r| r.uid).collect()
    }

    #[test]
    fn sort_order_matches_the_reference_with_ties() {
        let rows = vec![
            row(1, "2026-01-02T00:00:00Z", "wrld_b:1", 10),
            row(2, "2026-01-01T00:00:00Z", "wrld_a:1", 10),
            row(3, "2026-01-02T00:00:00Z", "wrld_b:1", 10),
            row(4, "", "wrld_a:1", 0),
            row(5, "2026-01-03T00:00:00Z", "wrld_a:1", 5),
            row(6, "2026-01-02T00:00:00Z", "wrld_a:1", 10),
        ];
        for key in [SortKey::Date, SortKey::Location, SortKey::Duration] {
            for desc in [false, true] {
                let out: Vec<u64> = filter_and_sort(&rows, "", Range::default(), key, desc)
                    .iter()
                    .map(|r| r.uid)
                    .collect();
                assert_eq!(out, reference_sort(&rows, key, desc), "{key:?} {desc}");
            }
        }
    }

    #[test]
    fn chart_cache_is_stale_when_any_input_changes() {
        let friends: HashMap<String, ()> = [("usr_f".to_string(), ())].into();
        let others: HashMap<String, ()> = [("usr_g".to_string(), ())].into();
        let favorites = HashSet::new();
        let starred: HashSet<String> = ["usr_f".to_string()].into();
        let extra = vec![("wrld_a".to_string(), "A".to_string())];
        let inputs = || ChartInputs {
            activity_rev: 1,
            day: "2026-01-01",
            user: "usr_me",
            extra_worlds: &[],
            solo_visible: true,
            no_friend_visible: true,
            collapsed: false,
            friends: &friends,
            favorites: &favorites,
        };
        let cache = ChartCache::new(&inputs(), Vec::new(), 0.);
        assert!(cache.matches(&inputs()));
        let changed = [
            ChartInputs {
                activity_rev: 2,
                ..inputs()
            },
            ChartInputs {
                day: "2026-01-02",
                ..inputs()
            },
            ChartInputs {
                user: "usr_other",
                ..inputs()
            },
            ChartInputs {
                extra_worlds: &extra,
                ..inputs()
            },
            ChartInputs {
                solo_visible: false,
                ..inputs()
            },
            ChartInputs {
                no_friend_visible: false,
                ..inputs()
            },
            ChartInputs {
                collapsed: true,
                ..inputs()
            },
            ChartInputs {
                friends: &others,
                ..inputs()
            },
            ChartInputs {
                favorites: &starred,
                ..inputs()
            },
        ];
        for other in &changed {
            assert!(!cache.matches(other));
        }
    }

    #[test]
    fn default_day_prefers_selection() {
        let days = vec!["2026-01-03".to_string(), "2026-01-01".to_string()];
        assert_eq!(select_default_day("2026-01-01", &days), "2026-01-01");
        assert_eq!(select_default_day("2025-01-01", &days), "2026-01-03");
        assert_eq!(select_default_day("x", &[]), "x");
    }
}
