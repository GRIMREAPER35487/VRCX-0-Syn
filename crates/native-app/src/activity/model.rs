//! `activityPageModel.ts`: the page's pure rules (the range and window
//! paging, the heatmap totals, the access shares), with no drawing.

use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, Offset, TimeZone};
use vrcx_0_contracts::activity_page::{
    ActivityCompanionOrder, ActivityPageAccessSlice, ActivityPageSummary, ActivityPageView,
};

pub const KEY_RANGE: &str = "activityPageRange";
pub const KEY_SHOW_HOME: &str = "activityPageShowHomeWorld";
pub const KEY_COMPANION_ORDER: &str = "activityPageCompanionOrder";

const DAY_MS: i64 = 86_400_000;
const MINUTE_MS: i64 = 60_000;
const HOURS_PER_DAY: usize = 24;
const LATE_NIGHT_HOURS: [usize; 6] = [0, 1, 2, 3, 4, 5];
const MIN_ACCESS_SHARE_PERCENT: i64 = 1;

/// `normalizeCompanionOrder`.
pub fn normalize_companion_order(value: Option<&str>) -> ActivityCompanionOrder {
    match value {
        Some("days") => ActivityCompanionOrder::Days,
        _ => ActivityCompanionOrder::Minutes,
    }
}

/// The stored text of a companion order.
pub fn companion_order_name(order: ActivityCompanionOrder) -> &'static str {
    match order {
        ActivityCompanionOrder::Days => "days",
        ActivityCompanionOrder::Minutes => "minutes",
    }
}

/// `homeWorldIdFrom`: the world part of the home location.
pub fn home_world_id_from(home_location: Option<&str>) -> String {
    let value = home_location.unwrap_or("").trim();
    if value.starts_with("wrld_") {
        value.split(':').next().unwrap_or("").to_string()
    } else {
        String::new()
    }
}

/// `ActivityRange`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    All,
    Days30,
    Days90,
    Days180,
    Days365,
}

/// `ACTIVITY_RANGE_OPTIONS`.
pub const RANGE_OPTIONS: [Range; 5] = [
    Range::All,
    Range::Days30,
    Range::Days90,
    Range::Days180,
    Range::Days365,
];

/// `DEFAULT_ACTIVITY_RANGE`.
pub const DEFAULT_RANGE: Range = Range::Days30;

impl Range {
    /// The stored text (`all`, `30`, ...).
    pub fn name(self) -> &'static str {
        match self {
            Range::All => "all",
            Range::Days30 => "30",
            Range::Days90 => "90",
            Range::Days180 => "180",
            Range::Days365 => "365",
        }
    }

    /// `rangeDaysFor`.
    pub fn days(self) -> i64 {
        match self {
            Range::All => 0,
            Range::Days30 => 30,
            Range::Days90 => 90,
            Range::Days180 => 180,
            Range::Days365 => 365,
        }
    }
}

/// `normalizeActivityRange`.
pub fn normalize_range(value: Option<&str>) -> Range {
    RANGE_OPTIONS
        .iter()
        .copied()
        .find(|r| Some(r.name()) == value)
        .unwrap_or(DEFAULT_RANGE)
}

/// `utcOffsetMinutes`: the local zone's offset from UTC now.
pub fn utc_offset_minutes() -> i64 {
    i64::from(Local::now().offset().fix().local_minus_utc()) / 60
}

/// `ActivityWindowOverride`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowOverride {
    pub range_days: i64,
    pub window_to_ms: i64,
    pub custom: bool,
}

/// `localDayEndMs`.
pub fn local_day_end_ms(ms: i64, offset_minutes: i64) -> i64 {
    let offset_ms = offset_minutes * MINUTE_MS;
    (ms + offset_ms).div_euclid(DAY_MS) * DAY_MS + DAY_MS - offset_ms
}

/// `windowEndsNow`.
pub fn window_ends_now(view: &ActivityPageView, now_ms: i64) -> bool {
    view.window_to_ms >= local_day_end_ms(now_ms, view.utc_offset_minutes)
}

/// `Date.parse` of an ISO time, in ms.
fn parse_iso_ms(text: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(text.trim())
        .ok()
        .map(|d| d.timestamp_millis())
}

/// `canPageBack`.
pub fn can_page_back(view: &ActivityPageView) -> bool {
    view.range_days > 0
        && parse_iso_ms(&view.coverage.first_source_at).is_some_and(|ms| ms < view.window_from_ms)
}

/// `previousWindow`.
pub fn previous_window(view: &ActivityPageView, current: Option<WindowOverride>) -> WindowOverride {
    WindowOverride {
        range_days: view.range_days,
        window_to_ms: view.window_from_ms,
        custom: current.is_some_and(|w| w.custom),
    }
}

/// `nextWindow`: `None` is the live window.
pub fn next_window(
    view: &ActivityPageView,
    current: Option<WindowOverride>,
    now_ms: i64,
) -> Option<WindowOverride> {
    let current_end = local_day_end_ms(now_ms, view.utc_offset_minutes);
    let next_to = (view.window_to_ms + view.range_days * DAY_MS).min(current_end);
    let custom = current.is_some_and(|w| w.custom);
    if next_to >= current_end && !custom {
        return None;
    }
    Some(WindowOverride {
        range_days: view.range_days,
        window_to_ms: next_to,
        custom,
    })
}

fn utc_day_ms(date: NaiveDate) -> i64 {
    date.and_time(NaiveTime::MIN).and_utc().timestamp_millis()
}

/// `customWindow`.
pub fn custom_window(from: NaiveDate, to: NaiveDate, offset_minutes: i64) -> WindowOverride {
    let (from_day, to_day) = (utc_day_ms(from), utc_day_ms(to));
    let (start, end) = (from_day.min(to_day), from_day.max(to_day));
    WindowOverride {
        range_days: (end - start + DAY_MS / 2).div_euclid(DAY_MS) + 1,
        window_to_ms: end + DAY_MS - offset_minutes * MINUTE_MS,
        custom: true,
    }
}

/// `parseLocalDate` of a `YYYY-MM-DD` key (missing parts 0 / 1, rolling
/// over like `new Date(y, m - 1, d)`).
pub fn parse_local_date(key: &str) -> NaiveDate {
    let mut parts = key.split('-').map(|p| p.trim().parse::<i64>().unwrap_or(0));
    let year = parts.next().unwrap_or(0);
    let month = parts.next().unwrap_or(0);
    let day = parts.next().unwrap_or(0);
    let day = if day == 0 { 1 } else { day };
    let first =
        NaiveDate::from_ymd_opt(i32::try_from(year).unwrap_or(1970), 1, 1).unwrap_or_default();
    let by_month = first
        .checked_add_months(chrono::Months::new(
            u32::try_from((month - 1).max(0)).unwrap_or(0),
        ))
        .unwrap_or(first);
    by_month
        .checked_add_signed(Duration::days(day - 1))
        .unwrap_or(by_month)
}

/// `localDateRange`: the first day's start to the last day's 23:59:59.999.
pub fn local_date_range(start_date: &str, end_date: &str) -> (NaiveDateTime, NaiveDateTime) {
    let from = parse_local_date(start_date).and_time(NaiveTime::MIN);
    let to = parse_local_date(end_date)
        .and_hms_milli_opt(23, 59, 59, 999)
        .unwrap_or(from);
    (from, to)
}

/// `dateKeyAt`: the day key of an instant shifted by the offset.
fn date_key_at(ms: i64, offset_minutes: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms + offset_minutes * MINUTE_MS)
        .map(|d| {
            let d = d.naive_utc();
            format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day())
        })
        .unwrap_or_default()
}

/// `windowDateRange`.
pub fn window_date_range(
    window: &WindowOverride,
    offset_minutes: i64,
) -> (NaiveDateTime, NaiveDateTime) {
    local_date_range(
        &date_key_at(
            window.window_to_ms - window.range_days * DAY_MS,
            offset_minutes,
        ),
        &date_key_at(window.window_to_ms - 1, offset_minutes),
    )
}

/// `ActivityPeriodDirection`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    More,
    Less,
    Same,
}

/// `periodDirection`.
pub fn period_direction(current_minutes: i64, previous_minutes: i64) -> Direction {
    if current_minutes == previous_minutes {
        Direction::Same
    } else if current_minutes > previous_minutes {
        Direction::More
    } else {
        Direction::Less
    }
}

/// `averageMinutesPerDay`.
pub fn average_minutes_per_day(summary: &ActivityPageSummary) -> i64 {
    if summary.window_days > 0 {
        (summary.total_minutes as f64 / summary.window_days as f64).round() as i64
    } else {
        0
    }
}

/// `accessShare`.
pub fn access_share(minutes: i64, total_minutes: i64) -> i64 {
    if total_minutes > 0 {
        (minutes as f64 / total_minutes as f64 * 100.).round() as i64
    } else {
        0
    }
}

/// `hasAnyActivity`.
pub fn has_any_activity(view: Option<&ActivityPageView>) -> bool {
    view.is_some_and(|v| v.summary.total_minutes > 0)
}

/// `accessBucketLabelKey`.
pub fn access_bucket_label_key(access: &str) -> String {
    format!("view.activity.access.{access}")
}

/// `visibleAccessSlices`: the slices of at least 1%.
pub fn visible_access_slices(slices: &[ActivityPageAccessSlice]) -> Vec<ActivityPageAccessSlice> {
    let total: i64 = slices.iter().map(|s| s.minutes).sum();
    slices
        .iter()
        .filter(|s| access_share(s.minutes, total) >= MIN_ACCESS_SHARE_PERCENT)
        .cloned()
        .collect()
}

/// `normalizeHeatmapBuckets`: each active bucket's rank among the active
/// ones, 0 to 1.
pub fn normalize_heatmap_buckets(raw: &[f64]) -> Vec<f64> {
    let mut active: Vec<f64> = raw.iter().copied().filter(|v| *v > 0.).collect();
    if active.is_empty() {
        return vec![0.; raw.len()];
    }
    active.sort_by(|a, b| a.total_cmp(b));
    raw.iter()
        .map(|v| {
            if *v <= 0. {
                0.
            } else {
                active.iter().filter(|s| **s <= *v).count() as f64 / active.len() as f64
            }
        })
        .collect()
}

/// `hourTotals`: the minutes of each hour over the seven days.
pub fn hour_totals(raw: &[f64]) -> [f64; HOURS_PER_DAY] {
    let mut totals = [0.; HOURS_PER_DAY];
    if raw.len() < 7 * HOURS_PER_DAY {
        return totals;
    }
    for day in 0..7 {
        for (hour, total) in totals.iter_mut().enumerate() {
            let value = raw[day * HOURS_PER_DAY + hour];
            if value.is_finite() {
                *total += value;
            }
        }
    }
    totals
}

/// `peakHour`.
pub fn peak_hour(raw: &[f64]) -> Option<usize> {
    let totals = hour_totals(raw);
    let mut best: Option<usize> = None;
    let mut best_total = 0.;
    for (hour, total) in totals.iter().enumerate() {
        if *total > best_total {
            best = Some(hour);
            best_total = *total;
        }
    }
    best
}

/// `lateNightShare`: the percent of the minutes between midnight and 6am.
pub fn late_night_share(raw: &[f64]) -> i64 {
    if raw.len() < 7 * HOURS_PER_DAY {
        return 0;
    }
    let (mut late, mut total) = (0., 0.);
    for day in 0..7 {
        for hour in 0..HOURS_PER_DAY {
            let value = raw[day * HOURS_PER_DAY + hour];
            let value = if value.is_finite() { value } else { 0. };
            total += value;
            if LATE_NIGHT_HOURS.contains(&hour) {
                late += value;
            }
        }
    }
    if total > 0. {
        (late / total * 100.).round() as i64
    } else {
        0
    }
}

/// The local day's start in ms, for a local calendar day.
pub fn local_day_start_ms(date: NaiveDate) -> i64 {
    match Local.from_local_datetime(&date.and_time(NaiveTime::MIN)) {
        chrono::LocalResult::Single(t) => t.timestamp_millis(),
        chrono::LocalResult::Ambiguous(t, _) => t.timestamp_millis(),
        chrono::LocalResult::None => date.and_time(NaiveTime::MIN).and_utc().timestamp_millis(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vrcx_0_contracts::activity_page::ActivityPageCoverage;

    fn view(range_days: i64, from: i64, to: i64, first: &str) -> ActivityPageView {
        ActivityPageView {
            range_days,
            utc_offset_minutes: 0,
            window_from_ms: from,
            window_to_ms: to,
            coverage: ActivityPageCoverage {
                from: String::new(),
                to: String::new(),
                first_source_at: first.into(),
            },
            ..ActivityPageView::default()
        }
    }

    #[test]
    fn normalizes_stored_choices() {
        assert_eq!(normalize_range(Some("90")), Range::Days90);
        assert_eq!(normalize_range(Some("all")), Range::All);
        assert_eq!(normalize_range(Some("7")), DEFAULT_RANGE);
        assert_eq!(normalize_range(None), DEFAULT_RANGE);
        assert_eq!(Range::All.days(), 0);
        assert_eq!(Range::Days365.days(), 365);
        assert_eq!(
            normalize_companion_order(Some("days")),
            ActivityCompanionOrder::Days
        );
        assert_eq!(
            normalize_companion_order(Some("x")),
            ActivityCompanionOrder::Minutes
        );
    }

    #[test]
    fn home_world_keeps_the_world_part() {
        assert_eq!(home_world_id_from(Some(" wrld_a:123~x ")), "wrld_a");
        assert_eq!(home_world_id_from(Some("offline")), "");
        assert_eq!(home_world_id_from(None), "");
    }

    #[test]
    fn day_end_follows_the_offset() {
        // 1970-01-02T00:00Z is the end of day one in UTC.
        assert_eq!(local_day_end_ms(0, 0), DAY_MS);
        // At UTC+9 the local day ends at 15:00Z.
        assert_eq!(local_day_end_ms(0, 540), DAY_MS - 540 * MINUTE_MS);
        assert_eq!(local_day_end_ms(-1, 0), 0);
    }

    #[test]
    fn paging_back_needs_older_data() {
        let v = view(30, 10 * DAY_MS, 40 * DAY_MS, "1970-01-02T00:00:00.000Z");
        assert!(can_page_back(&v));
        let v = view(30, DAY_MS, 31 * DAY_MS, "1970-01-02T00:00:00.000Z");
        assert!(!can_page_back(&v));
        let v = view(0, 10 * DAY_MS, 40 * DAY_MS, "1970-01-02T00:00:00.000Z");
        assert!(!can_page_back(&v));
        let v = view(30, 10 * DAY_MS, 40 * DAY_MS, "");
        assert!(!can_page_back(&v));
    }

    #[test]
    fn previous_window_ends_where_this_one_starts() {
        let v = view(30, 10 * DAY_MS, 40 * DAY_MS, "");
        let w = previous_window(&v, None);
        assert_eq!(w.window_to_ms, 10 * DAY_MS);
        assert_eq!(w.range_days, 30);
        assert!(!w.custom);
        let c = previous_window(
            &v,
            Some(WindowOverride {
                range_days: 3,
                window_to_ms: 5,
                custom: true,
            }),
        );
        assert!(c.custom);
    }

    #[test]
    fn next_window_returns_to_live() {
        let now = 100 * DAY_MS + 5;
        let end = local_day_end_ms(now, 0);
        let v = view(30, end - 90 * DAY_MS, end - 60 * DAY_MS, "");
        let next = next_window(&v, Some(previous_window(&v, None)), now).unwrap();
        assert_eq!(next.window_to_ms, end - 30 * DAY_MS);
        // A step that reaches today goes live unless the window is custom.
        let live = view(30, end - 30 * DAY_MS, end - 15 * DAY_MS, "");
        assert_eq!(next_window(&live, None, now), None);
        let custom = WindowOverride {
            range_days: 30,
            window_to_ms: end - 15 * DAY_MS,
            custom: true,
        };
        assert_eq!(
            next_window(&live, Some(custom), now).map(|w| w.window_to_ms),
            Some(end)
        );
        assert!(window_ends_now(&view(30, 0, end, ""), now));
        assert!(!window_ends_now(&view(30, 0, end - 1, ""), now));
    }

    #[test]
    fn custom_window_covers_the_days_inclusive() {
        let a = NaiveDate::from_ymd_opt(2024, 3, 1).unwrap();
        let b = NaiveDate::from_ymd_opt(2024, 3, 10).unwrap();
        let w = custom_window(b, a, 0);
        assert_eq!(w.range_days, 10);
        assert!(w.custom);
        assert_eq!(w.window_to_ms, utc_day_ms(b) + DAY_MS);
        let w = custom_window(a, a, 60);
        assert_eq!(w.range_days, 1);
        assert_eq!(w.window_to_ms, utc_day_ms(a) + DAY_MS - 60 * MINUTE_MS);
    }

    #[test]
    fn window_date_range_reads_back_the_days() {
        let a = NaiveDate::from_ymd_opt(2024, 3, 1).unwrap();
        let b = NaiveDate::from_ymd_opt(2024, 3, 10).unwrap();
        let w = custom_window(a, b, 0);
        let (from, to) = window_date_range(&w, 0);
        assert_eq!(from.date(), a);
        assert_eq!(to.date(), b);
        assert_eq!(
            to.time(),
            NaiveTime::from_hms_milli_opt(23, 59, 59, 999).unwrap()
        );
    }

    #[test]
    fn local_dates_parse_and_roll_over() {
        assert_eq!(
            parse_local_date("2024-02-29"),
            NaiveDate::from_ymd_opt(2024, 2, 29).unwrap()
        );
        assert_eq!(
            parse_local_date("2024-01-32"),
            NaiveDate::from_ymd_opt(2024, 2, 1).unwrap()
        );
        assert_eq!(
            parse_local_date("2024-05"),
            NaiveDate::from_ymd_opt(2024, 5, 1).unwrap()
        );
        let (from, to) = local_date_range("2024-03-01", "2024-03-02");
        assert_eq!(from.date(), NaiveDate::from_ymd_opt(2024, 3, 1).unwrap());
        assert_eq!(to.date(), NaiveDate::from_ymd_opt(2024, 3, 2).unwrap());
    }

    #[test]
    fn direction_and_shares() {
        assert_eq!(period_direction(5, 5), Direction::Same);
        assert_eq!(period_direction(6, 5), Direction::More);
        assert_eq!(period_direction(4, 5), Direction::Less);
        assert_eq!(access_share(1, 3), 33);
        assert_eq!(access_share(2, 3), 67);
        assert_eq!(access_share(1, 0), 0);
        let summary = ActivityPageSummary {
            total_minutes: 100,
            window_days: 3,
            ..ActivityPageSummary::default()
        };
        assert_eq!(average_minutes_per_day(&summary), 33);
        assert_eq!(average_minutes_per_day(&ActivityPageSummary::default()), 0);
        assert_eq!(
            access_bucket_label_key("friendsPlus"),
            "view.activity.access.friendsPlus"
        );
    }

    #[test]
    fn tiny_access_slices_are_hidden() {
        let slice = |access: &str, minutes| ActivityPageAccessSlice {
            access: access.into(),
            minutes,
        };
        let shown = visible_access_slices(&[
            slice("public", 1000),
            slice("group", 1),
            slice("invite", 50),
        ]);
        let names: Vec<&str> = shown.iter().map(|s| s.access.as_str()).collect();
        assert_eq!(names, ["public", "invite"]);
    }

    #[test]
    fn any_activity_needs_minutes() {
        assert!(!has_any_activity(None));
        let mut v = view(30, 0, 1, "");
        assert!(!has_any_activity(Some(&v)));
        v.summary.total_minutes = 1;
        assert!(has_any_activity(Some(&v)));
    }

    #[test]
    fn heatmap_ranks_active_buckets() {
        let n = normalize_heatmap_buckets(&[0., 10., 20., 20., 40.]);
        assert_eq!(n, vec![0., 0.25, 0.75, 0.75, 1.]);
        assert_eq!(normalize_heatmap_buckets(&[0., 0.]), vec![0., 0.]);
    }

    fn week(set: &[(usize, usize, f64)]) -> Vec<f64> {
        let mut raw = vec![0.; 7 * 24];
        for (day, hour, v) in set {
            raw[day * 24 + hour] = *v;
        }
        raw
    }

    #[test]
    fn hours_peak_and_late_night() {
        let raw = week(&[(0, 22, 60.), (3, 22, 60.), (1, 2, 30.), (2, 12, 30.)]);
        let totals = hour_totals(&raw);
        assert_eq!(totals[22], 120.);
        assert_eq!(peak_hour(&raw), Some(22));
        // 30 of 180 minutes fall before 6am.
        assert_eq!(late_night_share(&raw), 17);
        assert_eq!(peak_hour(&week(&[])), None);
        assert_eq!(peak_hour(&[1.0; 10]), None);
        assert_eq!(late_night_share(&[1.0; 10]), 0);
        assert_eq!(late_night_share(&week(&[])), 0);
    }
}
