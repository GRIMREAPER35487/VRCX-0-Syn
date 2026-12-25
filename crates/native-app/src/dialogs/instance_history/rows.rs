//! `previousInstancesRows.ts` and the data half of
//! `previousInstancesChart.ts`: the instance visit rows, their players, the
//! search and sort, and the timeline's rows.

use std::collections::HashMap;
use std::ops::Deref;
use std::rc::Rc;

use vrcx_0_contracts::game_log::GameLogPreviousInstanceWorldOutput;
use vrcx_0_contracts::game_log_query::{GameLogInstancePlayerOutput, GameLogPlayerDetailOutput};
use vrcx_0_contracts::AvatarWearSegment;
use vrcx_0_native_kit::dates::{time_to_text, DateValue, TimeUnitLabels};

use crate::entity::format::info_chart_height;
use crate::roster::Place;

/// Rows with a revision that every change bumps, so that data derived from
/// them knows when to be built again. Read it as a slice.
#[derive(Debug)]
pub struct Tracked<T> {
    items: Vec<T>,
    rev: u64,
}

impl<T> From<Vec<T>> for Tracked<T> {
    fn from(items: Vec<T>) -> Self {
        Self { items, rev: 0 }
    }
}

impl<T> Deref for Tracked<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.items
    }
}

impl<T> Tracked<T> {
    pub fn rev(&self) -> u64 {
        self.rev
    }

    pub fn set(&mut self, items: Vec<T>) {
        self.items = items;
        self.rev += 1;
    }

    pub fn retain(&mut self, keep: impl FnMut(&T) -> bool) {
        self.items.retain(keep);
        self.rev += 1;
    }
}

/// Whether `row` stays after `deleted` was removed, which drops every
/// recorded visit of its instance `location`. The pinned current instance
/// has no record, so it stays unless it was the one removed.
pub fn survives_delete(row: &InstanceRow, deleted: &InstanceRow, location: &str) -> bool {
    row != deleted && (row.created_at.is_empty() || row.location() != location)
}

/// The last value built and the inputs (`key`) it was built from.
pub struct Memo<K, V>(Option<(K, Rc<V>)>);

impl<K, V> Default for Memo<K, V> {
    fn default() -> Self {
        Self(None)
    }
}

impl<K: PartialEq, V> Memo<K, V> {
    /// The value for `key`, built only when the key changed.
    pub fn get(&mut self, key: K, build: impl FnOnce(&K) -> V) -> Rc<V> {
        if let Some((_, value)) = self.0.as_ref().filter(|(k, _)| *k == key) {
            return value.clone();
        }
        let value = Rc::new(build(&key));
        self.0 = Some((key, value.clone()));
        value
    }
}

/// `DIALOG_INSTANCE_HISTORY_LIMIT`.
pub const LIMIT: usize = 50;
/// `PREVIOUS_INSTANCE_COUNT_CAP`.
const COUNT_CAP: usize = 10_000;
/// `VISIT_BOUNDARY_TOLERANCE_MS`.
const VISIT_BOUNDARY_TOLERANCE_MS: f64 = 60_000.;

/// `new Date(value).getTime()` for a stored timestamp, 0 when unset or
/// invalid (`createdTime`, `timestampMs`).
pub fn ms_of(value: &str) -> f64 {
    if value.is_empty() {
        return 0.;
    }
    DateValue::Text(value)
        .timestamp()
        .map(|ts| ts.as_millisecond() as f64)
        .filter(|ms| *ms > 0.)
        .unwrap_or(0.)
}

/// `timeToText(ms)` with the default unit labels.
pub fn duration_text(ms: f64, seconds: bool) -> String {
    time_to_text(ms, seconds, &TimeUnitLabels::default(), " ")
}

/// `formatPreviousInstanceCount`.
pub fn format_count(count: usize) -> String {
    if count >= COUNT_CAP {
        "9999+".into()
    } else {
        count.to_string()
    }
}

/// A `PreviousInstanceRow`: one recorded visit of an instance
/// (`getPreviousInstancesByWorldId`), or the instance the dialog was
/// opened on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InstanceRow {
    pub id: i64,
    pub created_at: String,
    pub location: String,
    pub world_id: String,
    pub world_name: String,
    pub group_name: String,
    /// `time`: how long the visit lasted (ms).
    pub time: i64,
}

impl From<GameLogPreviousInstanceWorldOutput> for InstanceRow {
    fn from(r: GameLogPreviousInstanceWorldOutput) -> Self {
        Self {
            id: r.id,
            world_id: Place::parse(&r.location).world_id,
            created_at: r.created_at,
            location: r.location,
            world_name: r.world_name,
            group_name: r.group_name,
            time: r.time,
        }
    }
}

/// `getPreviousInstancesByGroupId`: the rows have no id.
impl From<vrcx_0_contracts::game_log::GameLogPreviousInstanceGroupOutput> for InstanceRow {
    fn from(r: vrcx_0_contracts::game_log::GameLogPreviousInstanceGroupOutput) -> Self {
        Self {
            id: 0,
            world_id: Place::parse(&r.location).world_id,
            created_at: r.created_at,
            location: r.location,
            world_name: r.world_name,
            group_name: r.group_name,
            time: r.time,
        }
    }
}

impl InstanceRow {
    /// `rowLocation`.
    pub fn location(&self) -> String {
        if !self.location.is_empty() {
            self.location.clone()
        } else if !self.world_id.is_empty() {
            self.world_id.clone()
        } else if self.id != 0 {
            self.id.to_string()
        } else {
            String::new()
        }
    }

    pub fn place(&self) -> Place {
        Place::parse(&self.location())
    }

    /// `rowOwnerUserId`: the `~private(usr_…)`-style owner.
    pub fn owner_user_id(&self) -> String {
        self.place().user_id
    }

    /// `rowOwnerGroupId`.
    pub fn owner_group_id(&self) -> String {
        self.place().group_id
    }

    /// `createdTime`.
    pub fn created_ms(&self) -> f64 {
        ms_of(&self.created_at)
    }

    /// `rowDurationValue`.
    pub fn duration_ms(&self) -> f64 {
        self.time as f64
    }

    /// `rowDuration`: the stay, or an em dash.
    pub fn duration(&self) -> String {
        let value = self.duration_ms();
        if value > 0. {
            duration_text(value, false)
        } else {
            "\u{2014}".into()
        }
    }

    /// `previousInstanceVisitWindow`: when the visit started and ended.
    pub fn visit_window(&self) -> Option<(f64, f64)> {
        let created = self.created_ms();
        if created == 0. {
            return None;
        }
        let duration = self.duration_ms().max(0.);
        let end = if duration > 0. {
            created + duration
        } else {
            created
        };
        let duration_start = if duration > 0. {
            (end - duration).max(0.)
        } else {
            created
        };
        Some((created.min(duration_start), created.max(end)))
    }

    /// `rowSearchText`, lowercased.
    pub fn search_text(&self) -> String {
        let owner = self.owner_user_id();
        [
            self.created_at.as_str(),
            self.location.as_str(),
            self.world_id.as_str(),
            self.world_name.as_str(),
            self.group_name.as_str(),
            owner.as_str(),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
    }

    /// The `getRowId`-like key the list rows use.
    pub fn key(&self, index: usize) -> String {
        let tail = if self.id != 0 {
            self.id.to_string()
        } else if !self.created_at.is_empty() {
            self.created_at.clone()
        } else {
            index.to_string()
        };
        format!("{}:{tail}", self.location())
    }
}

/// `rowMatchesSearch`: the row's text and what it shows (`displayed`),
/// case-insensitively (`Intl.Collator` `sensitivity: 'base'`).
pub fn matches_search(row: &InstanceRow, query: &str, displayed: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    let text = if displayed.is_empty() {
        row.search_text()
    } else {
        format!("{} {}", row.search_text(), displayed.to_lowercase())
    };
    text.contains(&query)
}

/// `sortPreviousInstanceRows(rows, 'date', true)`: newest first, stable.
pub fn sort_by_date_desc(rows: &mut [InstanceRow]) {
    // `created_ms` is a whole, non-negative number of milliseconds.
    rows.sort_by_cached_key(|row| std::cmp::Reverse(row.created_ms() as i64));
}

/// `useLocationPreviousInstancesDialog`'s rows: the current instance first
/// (when given), then the recorded visits newest first.
pub fn with_current(current: Option<InstanceRow>, visits: Vec<InstanceRow>) -> Vec<InstanceRow> {
    let current_location = current
        .as_ref()
        .map(|c| c.location.trim().to_string())
        .unwrap_or_default();
    let mut rows: Vec<InstanceRow> = current.into_iter().chain(visits).collect();
    // The current instance leads; the rest newest first, undated last (a
    // total order: `Date.parse` gives NaN for those, which keeps them put).
    rows.sort_by(|left, right| {
        let lead = |row: &InstanceRow| {
            !current_location.is_empty() && row.location.trim() == current_location
        };
        lead(right).cmp(&lead(left)).then_with(|| {
            ms_of(&right.created_at)
                .partial_cmp(&ms_of(&left.created_at))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    rows
}

// ---------------------------------------------------------------- Players

/// A row of `getPlayersFromInstance`: one per player, first join to last
/// leave, with the name and affinity it is shown with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerRow {
    pub created_at: String,
    pub left_at: String,
    pub display_name: String,
    pub user_id: String,
    pub time: i64,
    pub count: i64,
    /// `resolvePlayerDisplayName`.
    pub shown_name: String,
    pub is_friend: bool,
    pub is_favorite: bool,
}

impl From<GameLogInstancePlayerOutput> for PlayerRow {
    fn from(r: GameLogInstancePlayerOutput) -> Self {
        Self {
            created_at: r.created_at,
            left_at: r.left_at,
            display_name: r.display_name,
            user_id: r.user_id,
            time: r.time,
            count: r.count,
            ..Self::default()
        }
    }
}

/// `normalizePlayerRows`: the longest stay first.
pub fn normalize_players(mut rows: Vec<PlayerRow>) -> Vec<PlayerRow> {
    rows.sort_by_key(|r| std::cmp::Reverse(r.time));
    rows
}

/// `playerDisplayName`.
pub fn player_display_name(name: &str) -> String {
    if name.is_empty() {
        "\u{2014}".into()
    } else {
        name.to_string()
    }
}

/// A name that does not say who the player is.
fn needs_known_name(name: &str, user_id: &str) -> bool {
    name.is_empty() || name == "-" || name == "\u{2014}" || name == user_id
}

/// `resolvePlayerDisplayName`: the recorded name, else the known one.
pub fn resolve_player_name(name: &str, user_id: &str, known: Option<&str>) -> String {
    let name = player_display_name(name);
    if !needs_known_name(&name, user_id) {
        return name;
    }
    match known {
        Some(known) if !known.is_empty() => known.to_string(),
        _ if !name.is_empty() => name,
        _ if !user_id.is_empty() => user_id.to_string(),
        _ => "-".into(),
    }
}

impl PlayerRow {
    /// `playerJoinMs`.
    pub fn join_ms(&self) -> f64 {
        let joined = ms_of(&self.created_at);
        let left = ms_of(&self.left_at);
        let duration = (self.time as f64).max(0.);
        if self.count <= 0 && left > 0. && duration > 0. {
            return (left - duration).max(0.);
        }
        joined
    }

    /// `playerLeaveMs`.
    pub fn leave_ms(&self) -> f64 {
        let left = ms_of(&self.left_at);
        if left > 0. {
            return left;
        }
        let joined = self.join_ms();
        let duration = (self.time as f64).max(0.);
        if joined > 0. && duration > 0. {
            joined + duration
        } else {
            0.
        }
    }

    /// Whether the player's name is still to be looked up.
    pub fn needs_profile(&self) -> bool {
        !self.user_id.is_empty()
            && needs_known_name(&player_display_name(&self.display_name), &self.user_id)
    }
}

// ---------------------------------------------------------------- Timeline

/// `InfoChartRow`.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartRow {
    pub user_id: String,
    pub display_name: String,
    pub join_ms: f64,
    pub leave_ms: f64,
    pub duration_ms: f64,
    pub is_self: bool,
    pub is_friend: bool,
    pub is_favorite: bool,
}

/// What the chart needs to know about the people in it.
pub struct ChartPeople<'a> {
    pub current_user_id: &'a str,
    pub friends: &'a dyn Fn(&str) -> bool,
    pub favorites: &'a dyn Fn(&str) -> bool,
    pub known_names: &'a HashMap<String, String>,
}

/// `normalizeInfoChartRows`: each detail row (a leave with its stay) as a
/// join-to-leave interval.
pub fn chart_rows(rows: &[GameLogPlayerDetailOutput], people: &ChartPeople) -> Vec<ChartRow> {
    rows.iter()
        .filter_map(|row| {
            let duration_ms = (row.time as f64).max(0.);
            let leave_ms = ms_of(&row.created_at);
            if leave_ms == 0. || row.user_id.is_empty() || duration_ms <= 0. {
                return None;
            }
            let name = player_display_name(&row.display_name);
            let display_name = if needs_known_name(&name, &row.user_id) {
                people
                    .known_names
                    .get(&row.user_id)
                    .cloned()
                    .unwrap_or_else(|| row.user_id.clone())
            } else {
                name
            };
            let is_self = row.user_id == people.current_user_id;
            Some(ChartRow {
                user_id: row.user_id.clone(),
                display_name,
                join_ms: leave_ms - duration_ms,
                leave_ms,
                duration_ms,
                is_self,
                is_friend: !is_self && (people.friends)(&row.user_id),
                is_favorite: !is_self && (people.favorites)(&row.user_id),
            })
        })
        .collect()
}

fn valid_interval(row: &ChartRow) -> bool {
    row.join_ms.is_finite()
        && row.leave_ms.is_finite()
        && row.leave_ms > row.join_ms
        && row.duration_ms > 0.
}

/// `buildInfoTimelineRows`: your own stays that overlap the visit, then
/// everyone else's clipped to them.
pub fn timeline_rows(rows: &[ChartRow], window: Option<(f64, f64)>) -> Vec<ChartRow> {
    let Some((start, end)) = window else {
        return Vec::new();
    };
    let valid: Vec<&ChartRow> = rows.iter().filter(|r| valid_interval(r)).collect();
    let selves: Vec<ChartRow> = valid
        .iter()
        .filter(|r| {
            r.is_self && r.join_ms <= end + VISIT_BOUNDARY_TOLERANCE_MS && r.leave_ms >= start
        })
        .map(|r| (*r).clone())
        .collect();
    if selves.is_empty() {
        return Vec::new();
    }
    let mut out = selves.clone();
    for row in valid.iter().filter(|r| !r.is_self) {
        for own in &selves {
            let join_ms = row.join_ms.max(own.join_ms);
            let leave_ms = row.leave_ms.min(own.leave_ms);
            if leave_ms > join_ms {
                out.push(ChartRow {
                    join_ms,
                    leave_ms,
                    duration_ms: leave_ms - join_ms,
                    ..(*row).clone()
                });
            }
        }
    }
    out
}

/// One bar of the chart: where it starts (ms after the chart's start) and
/// the stay it shows.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartBar {
    pub offset_ms: f64,
    pub entry: ChartRow,
}

/// `buildInfoChartOption`'s layout: one line per person (`firstEntries`)
/// with their stays as stacked bars, over `start..end`.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartLayout {
    pub start_ms: f64,
    pub end_ms: f64,
    pub lines: Vec<(ChartRow, Vec<ChartBar>)>,
}

pub fn chart_layout(rows: &[ChartRow]) -> Option<ChartLayout> {
    if rows.is_empty() {
        return None;
    }
    let start = rows.iter().map(|r| r.join_ms).fold(f64::INFINITY, f64::min);
    let end = rows
        .iter()
        .map(|r| r.leave_ms)
        .fold(f64::NEG_INFINITY, f64::max);
    if !start.is_finite() || !end.is_finite() || end <= start {
        return None;
    }
    // Joins within 3s of each other order by leave. That is not a total
    // order, which `slice::sort_by` may reject, so a stable insertion sort.
    let before = |l: &ChartRow, r: &ChartRow| {
        let diff = if (l.join_ms - r.join_ms).abs() < 3000. {
            l.leave_ms - r.leave_ms
        } else {
            l.join_ms - r.join_ms
        };
        diff < 0.
    };
    let mut sorted: Vec<ChartRow> = Vec::with_capacity(rows.len());
    for row in rows {
        let at = sorted
            .iter()
            .rposition(|placed| !before(row, placed))
            .map_or(0, |i| i + 1);
        sorted.insert(at, row.clone());
    }
    let mut lines: Vec<(ChartRow, Vec<ChartBar>)> = Vec::new();
    // Each user's bars stack: a bar starts where the one before it ends
    // plus the gap to its own join (`offset` / `tail`).
    let mut tails: HashMap<String, f64> = HashMap::new();
    for entry in sorted {
        let tail = tails.get(&entry.user_id).copied();
        let offset = match tail {
            Some(tail) => (entry.join_ms - start - tail).max(0.),
            None => (entry.join_ms - start).max(0.),
        };
        let begins = tail.unwrap_or(0.) + offset;
        tails.insert(entry.user_id.clone(), begins + entry.duration_ms);
        let bar = ChartBar {
            offset_ms: begins,
            entry: entry.clone(),
        };
        match lines
            .iter_mut()
            .find(|(first, _)| first.user_id == entry.user_id)
        {
            Some((_, bars)) => bars.push(bar),
            None => lines.push((entry, vec![bar])),
        }
    }
    Some(ChartLayout {
        start_ms: start,
        end_ms: end,
        lines,
    })
}

/// `INFO_CHART_BAR_WIDTH` / `INFO_CHART_GRID`.
pub const BAR_WIDTH: f32 = 12.;
pub const GRID_TOP: f32 = 50.;
pub const GRID_LEFT: f32 = 160.;
pub const GRID_RIGHT: f32 = 90.;
pub const GRID_BOTTOM: f32 = 24.;

/// `infoChartHeight`.
pub fn chart_height(rows: usize, top_inset: f32) -> f32 {
    info_chart_height(rows, BAR_WIDTH, top_inset)
}

/// `infoChartFirstBarTop`.
pub fn first_bar_top(rows: usize, top_inset: f32) -> f32 {
    let grid_top = GRID_TOP + top_inset;
    let band = (chart_height(rows, top_inset) - grid_top - GRID_BOTTOM) / rows.max(1) as f32;
    grid_top + band / 2. - BAR_WIDTH / 2.
}

/// `truncateLabel(value, 20)`.
pub fn truncate_label(text: &str) -> String {
    if text.chars().count() > 20 {
        format!("{}...", text.chars().take(20).collect::<String>())
    } else {
        text.to_string()
    }
}

// ---------------------------------------------------------------- Avatars

/// `AVATAR_LANE_COLORS`.
pub const AVATAR_LANE_COLORS: [u32; 6] =
    [0x7c9cf5, 0xf0a868, 0x6cc4a4, 0xe88aa8, 0xa78bfa, 0xd4c25a];

/// `spanVisitWindow`: the first worn avatar from the visit's start, each
/// until the next.
pub fn span_visit_window(
    segments: Vec<AvatarWearSegment>,
    start: i64,
    end: i64,
) -> Vec<AvatarWearSegment> {
    let next: Vec<Option<i64>> = (0..segments.len())
        .map(|i| segments.get(i + 1).map(|s| s.started_at_ms))
        .collect();
    segments
        .into_iter()
        .enumerate()
        .map(|(i, mut s)| {
            if i == 0 {
                s.started_at_ms = start;
            }
            s.ended_at_ms = next[i].unwrap_or(end);
            s
        })
        .collect()
}

/// `buildAvatarLaneSegments`: each segment within `start..end`, its colour
/// (one per avatar) and where it sits (percent).
pub fn avatar_lane(
    segments: &[AvatarWearSegment],
    start: f64,
    end: f64,
) -> Vec<(AvatarWearSegment, f64, f64, u32, f32, f32)> {
    let span = end - start;
    if span <= 0. {
        return Vec::new();
    }
    let in_range: Vec<&AvatarWearSegment> = segments
        .iter()
        .filter(|s| (s.ended_at_ms as f64) > start && (s.started_at_ms as f64) < end)
        .collect();
    let mut colors: Vec<(String, u32)> = Vec::new();
    let last = in_range.len().saturating_sub(1);
    in_range
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let from = if i == 0 {
                start
            } else {
                (s.started_at_ms as f64).max(start)
            };
            let to = if i == last {
                end
            } else {
                (s.ended_at_ms as f64).min(end)
            };
            let color = match colors.iter().find(|(id, _)| *id == s.avatar_id) {
                Some((_, c)) => *c,
                None => {
                    let c = AVATAR_LANE_COLORS[colors.len() % AVATAR_LANE_COLORS.len()];
                    colors.push((s.avatar_id.clone(), c));
                    c
                }
            };
            (
                (*s).clone(),
                from,
                to,
                color,
                ((from - start) / span * 100.) as f32,
                ((to - from) / span * 100.) as f32,
            )
        })
        .collect()
}

/// `segmentName`.
pub fn segment_name(segment: &AvatarWearSegment) -> String {
    if segment.name.is_empty() {
        segment.avatar_id.clone()
    } else {
        segment.name.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(location: &str, created_at: &str, time: i64) -> InstanceRow {
        InstanceRow {
            location: location.into(),
            created_at: created_at.into(),
            time,
            ..InstanceRow::default()
        }
    }

    #[test]
    fn the_current_instance_leads_then_newest_first() {
        let current = row("wrld_a:1", "", 0);
        let rows = with_current(
            Some(current),
            vec![
                row("wrld_a:2", "2024-01-01T00:00:00Z", 0),
                row("wrld_a:3", "2024-02-01T00:00:00Z", 0),
            ],
        );
        assert_eq!(rows[0].location, "wrld_a:1");
        assert_eq!(rows[1].location, "wrld_a:3");
    }

    #[test]
    fn date_sort_puts_undated_rows_last() {
        let mut rows = vec![
            row("wrld_a:1", "", 0),
            row("wrld_a:2", "2024-01-01T00:00:00Z", 0),
            row("wrld_a:3", "2024-02-01T00:00:00Z", 0),
        ];
        sort_by_date_desc(&mut rows);
        let order: Vec<_> = rows.iter().map(|r| r.location.as_str()).collect();
        assert_eq!(order, ["wrld_a:3", "wrld_a:2", "wrld_a:1"]);
    }

    #[test]
    fn search_reads_the_row_and_what_it_shows() {
        let r = InstanceRow {
            world_name: "The Black Cat".into(),
            ..row("wrld_a:1~private(usr_x)", "2024-01-01T00:00:00Z", 0)
        };
        assert!(matches_search(&r, "black", ""));
        assert!(matches_search(&r, "usr_x", ""));
        assert!(matches_search(&r, "alice", "Alice"));
        assert!(!matches_search(&r, "bob", "Alice"));
    }

    #[test]
    fn deleting_a_visit_drops_every_visit_of_its_instance() {
        let first = row("wrld_a:1", "2024-01-01T00:00:00Z", 1);
        let rejoin = row("wrld_a:1", "2024-01-02T00:00:00Z", 2);
        let other = row("wrld_a:2", "2024-01-03T00:00:00Z", 3);
        let current = row("wrld_a:1", "", 0);
        assert!(!survives_delete(&first, &first, "wrld_a:1"));
        assert!(!survives_delete(&rejoin, &first, "wrld_a:1"));
        assert!(survives_delete(&other, &first, "wrld_a:1"));
        assert!(survives_delete(&current, &first, "wrld_a:1"));
        assert!(!survives_delete(&current, &current, "wrld_a:1"));
    }

    #[test]
    fn every_change_to_tracked_rows_bumps_the_revision() {
        let mut rows = Tracked::from(vec![1, 2, 3]);
        assert_eq!(rows.rev(), 0);
        rows.set(vec![4, 5, 6]);
        assert_eq!((rows.rev(), rows.len()), (1, 3));
        rows.retain(|n| *n != 5);
        assert_eq!((rows.rev(), rows.len()), (2, 2));
    }

    #[test]
    fn a_memo_builds_again_only_for_a_new_key() {
        let mut memo: Memo<u64, u64> = Memo::default();
        let first = memo.get(1, |k| *k * 10);
        let same = memo.get(1, |_| 0);
        assert!(Rc::ptr_eq(&first, &same));
        assert_eq!(*memo.get(2, |k| *k * 10), 20);
    }

    #[test]
    fn filtering_sorted_rows_keeps_the_filter_then_sort_order() {
        let rows = vec![
            row("wrld_a:1", "2024-01-01T00:00:00Z", 1),
            row("wrld_b:1", "2024-03-01T00:00:00Z", 2),
            row("wrld_a:2", "2024-01-01T00:00:00Z", 3),
            row("wrld_a:3", "", 4),
            row("wrld_a:4", "2024-02-01T00:00:00Z", 5),
        ];
        let keep = |r: &&InstanceRow| matches_search(r, "wrld_a", "");
        let mut before: Vec<InstanceRow> = rows.iter().filter(keep).cloned().collect();
        sort_by_date_desc(&mut before);
        let mut sorted = rows.clone();
        sort_by_date_desc(&mut sorted);
        let after: Vec<InstanceRow> = sorted.iter().filter(keep).cloned().collect();
        assert_eq!(before, after);
        let order: Vec<_> = after.iter().map(|r| r.time).collect();
        assert_eq!(order, [5, 1, 3, 4]);
    }

    #[test]
    fn counts_cap_at_9999_plus() {
        assert_eq!(format_count(3), "3");
        assert_eq!(format_count(10_000), "9999+");
    }

    #[test]
    fn players_without_join_counts_join_from_their_leave() {
        let p = PlayerRow {
            created_at: "2024-01-01T00:00:00Z".into(),
            left_at: "2024-01-01T01:00:00Z".into(),
            time: 600_000,
            count: 0,
            ..PlayerRow::default()
        };
        assert_eq!(p.leave_ms() - p.join_ms(), 600_000.);
    }

    #[test]
    fn resolves_missing_names_from_known_users() {
        assert_eq!(resolve_player_name("Alice", "usr_a", Some("A")), "Alice");
        assert_eq!(resolve_player_name("usr_a", "usr_a", Some("A")), "A");
        assert_eq!(resolve_player_name("", "usr_a", None), "\u{2014}");
    }

    fn chart(user: &str, join: f64, leave: f64, is_self: bool) -> ChartRow {
        ChartRow {
            user_id: user.into(),
            display_name: user.into(),
            join_ms: join,
            leave_ms: leave,
            duration_ms: leave - join,
            is_self,
            is_friend: false,
            is_favorite: false,
        }
    }

    #[test]
    fn the_timeline_clips_others_to_your_stay() {
        let rows = vec![
            chart("me", 100., 200., true),
            chart("you", 50., 150., false),
            chart("late", 300., 400., false),
        ];
        let out = timeline_rows(&rows, Some((100., 200.)));
        assert_eq!(out.len(), 2);
        assert_eq!((out[1].join_ms, out[1].leave_ms), (100., 150.));
        assert!(timeline_rows(&rows, None).is_empty());
    }

    #[test]
    fn a_users_stays_stack_on_one_line() {
        let rows = vec![
            chart("me", 0., 100_000., true),
            chart("you", 10_000., 20_000., false),
            chart("you", 50_000., 60_000., false),
        ];
        let layout = chart_layout(&rows).unwrap();
        assert_eq!(layout.lines.len(), 2);
        assert_eq!(layout.lines[0].0.user_id, "me");
        let bars = &layout.lines[1].1;
        assert_eq!(bars[0].offset_ms, 10_000.);
        assert_eq!(bars[1].offset_ms, 50_000.);
    }

    #[test]
    fn avatar_lane_colours_repeat_per_avatar() {
        let seg = |id: &str, a: i64, b: i64| AvatarWearSegment {
            avatar_id: id.into(),
            name: String::new(),
            thumbnail_image_url: String::new(),
            image_url: String::new(),
            started_at_ms: a,
            ended_at_ms: b,
        };
        let lane = avatar_lane(
            &[seg("a", 0, 10), seg("b", 10, 20), seg("a", 20, 30)],
            0.,
            30.,
        );
        assert_eq!(lane[0].3, lane[2].3);
        assert_ne!(lane[0].3, lane[1].3);
        assert_eq!(lane[2].2, 30.);
    }
}
