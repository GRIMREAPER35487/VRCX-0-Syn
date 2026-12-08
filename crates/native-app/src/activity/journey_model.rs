//! `activityJourneyModel.ts`: the Journey view's pure rules (the day
//! paging, the visit merge and grouping, what each visit shows).

use std::collections::{BTreeMap, HashSet};

use chrono::{Datelike, Local, NaiveDate, TimeZone};
use vrcx_0_contracts::activity_page::{ActivityJourneyCompanion, ActivityJourneyVisit};

use super::model::{local_day_start_ms, parse_local_date};

pub const KEY_MODE: &str = "activityPageMode";
/// The WebView keeps the density in localStorage
/// (`VRCX_0_ActivityJourneyDensity`); the native app uses config.
pub const KEY_DENSITY: &str = "VRCX_nativeActivityJourneyDensity";

/// `ActivityPageMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageMode {
    Overview,
    Journey,
}

impl PageMode {
    pub fn name(self) -> &'static str {
        match self {
            PageMode::Overview => "overview",
            PageMode::Journey => "journey",
        }
    }
}

/// `normalizeActivityPageMode`.
pub fn normalize_mode(value: Option<&str>) -> PageMode {
    if value == Some("journey") {
        PageMode::Journey
    } else {
        PageMode::Overview
    }
}

/// `JourneyDensity`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density {
    Standard,
    Compact,
    Dense,
}

pub const DENSITIES: [Density; 3] = [Density::Standard, Density::Compact, Density::Dense];

impl Density {
    pub fn name(self) -> &'static str {
        match self {
            Density::Standard => "standard",
            Density::Compact => "compact",
            Density::Dense => "dense",
        }
    }

    pub fn limits(self) -> DensityLimits {
        match self {
            Density::Standard => DensityLimits {
                strangers: 4,
                photos: 6,
            },
            Density::Compact => DensityLimits {
                strangers: 3,
                photos: 4,
            },
            Density::Dense => DensityLimits {
                strangers: 2,
                photos: 3,
            },
        }
    }
}

/// `normalizeJourneyDensity`.
pub fn normalize_density(value: Option<&str>) -> Density {
    match value {
        Some("compact") => Density::Compact,
        Some("dense") => Density::Dense,
        _ => Density::Standard,
    }
}

/// `JourneyDensityLimits`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DensityLimits {
    pub strangers: usize,
    pub photos: usize,
}

/// `JOURNEY_PHOTO_PREVIEW_LIMIT`.
pub const PHOTO_PREVIEW_LIMIT: i64 = 6;
/// `JOURNEY_PAGE_DAYS`.
pub const PAGE_DAYS: usize = 7;
const BRIEF_VISIT_MS: i64 = 5 * 60_000;
const SMALL_INSTANCE_PEOPLE: usize = 10;

/// `JourneyPerson`.
#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub companion: ActivityJourneyCompanion,
    pub key: String,
    pub is_favorite: bool,
}

/// `JourneyVisitView`.
#[derive(Clone, Debug, PartialEq)]
pub struct VisitView {
    pub key: String,
    pub visit: ActivityJourneyVisit,
    pub duration_ms: i64,
    pub people_count: usize,
    pub friend_count: usize,
    pub shown_people: Vec<Person>,
    pub other_people: Vec<Person>,
    pub brief: bool,
}

/// `journeyDayBounds`: a local day's start and the next day's start, ms.
pub fn day_bounds(day_key: &str) -> (i64, i64) {
    let date = parse_local_date(day_key);
    let next = date.succ_opt().unwrap_or(date);
    (local_day_start_ms(date), local_day_start_ms(next))
}

/// `journeyVisitKey`.
pub fn visit_key(visit: &ActivityJourneyVisit) -> String {
    format!("{}@{}", visit.location, visit.start_ms)
}

/// `journeyDaysInRange`: the days overlapping the range, newest first.
pub fn days_in_range(days: &[String], from_ms: Option<i64>, to_ms: Option<i64>) -> Vec<String> {
    let mut found: Vec<String> = days
        .iter()
        .filter(|day| {
            let (from, to) = day_bounds(day);
            from_ms.is_none_or(|f| to > f) && to_ms.is_none_or(|t| from <= t)
        })
        .cloned()
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found
}

/// `journeyPageWindow`: the time window of one page of days.
pub fn page_window(
    day_list: &[String],
    start_index: usize,
    from_ms: Option<i64>,
    to_ms: Option<i64>,
) -> Option<(i64, i64)> {
    let page: &[String] = day_list.get(start_index..)?;
    let page = &page[..page.len().min(PAGE_DAYS)];
    let (first, last) = (page.first()?, page.last()?);
    let window_from = day_bounds(last).0;
    let window_to = day_bounds(first).1;
    Some((
        from_ms.map_or(window_from, |f| window_from.max(f)),
        to_ms.map_or(window_to, |t| window_to.min(t + 1)),
    ))
}

/// `mergeJourneyVisits`: by key, newest first.
pub fn merge_visits(
    current: &[ActivityJourneyVisit],
    page: &[ActivityJourneyVisit],
) -> Vec<ActivityJourneyVisit> {
    let mut by_key: BTreeMap<String, ActivityJourneyVisit> = BTreeMap::new();
    for visit in current.iter().chain(page) {
        by_key.insert(visit_key(visit), visit.clone());
    }
    let mut merged: Vec<ActivityJourneyVisit> = by_key.into_values().collect();
    merged.sort_by_key(|v| std::cmp::Reverse(v.start_ms));
    merged
}

/// `toLocalDayKey` of an instant.
pub fn local_day_key_of(ms: i64) -> String {
    match Local.timestamp_millis_opt(ms) {
        chrono::LocalResult::Single(t) | chrono::LocalResult::Ambiguous(t, _) => {
            let d: NaiveDate = t.date_naive();
            format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day())
        }
        chrono::LocalResult::None => String::new(),
    }
}

/// `groupJourneyVisitsByDay`: runs of visits starting the same local day.
pub fn group_by_day(visits: &[ActivityJourneyVisit]) -> Vec<(String, Vec<ActivityJourneyVisit>)> {
    let mut groups: Vec<(String, Vec<ActivityJourneyVisit>)> = Vec::new();
    for visit in visits {
        let day = local_day_key_of(visit.start_ms);
        match groups.last_mut() {
            Some((last, list)) if *last == day => list.push(visit.clone()),
            _ => groups.push((day, vec![visit.clone()])),
        }
    }
    groups
}

/// `buildJourneyVisitView`.
pub fn build_visit_view(
    visit: &ActivityJourneyVisit,
    favorites: &HashSet<String>,
    photo_count: i64,
    home_world_id: &str,
    limits: DensityLimits,
) -> VisitView {
    let people: Vec<Person> = visit
        .companions
        .iter()
        .map(|c| Person {
            key: if c.user_id.is_empty() {
                format!("name:{}", c.display_name)
            } else {
                c.user_id.clone()
            },
            is_favorite: !c.user_id.is_empty() && favorites.contains(&c.user_id),
            companion: c.clone(),
        })
        .collect();
    let is_close = |p: &Person| p.companion.is_friend || p.is_favorite;
    let close: Vec<Person> = people.iter().filter(|p| is_close(p)).cloned().collect();
    let strangers: Vec<Person> = if people.len() <= SMALL_INSTANCE_PEOPLE {
        people
            .iter()
            .filter(|p| !is_close(p))
            .take(limits.strangers)
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    let duration_ms = (visit.end_ms - visit.start_ms).max(0);
    let shown: Vec<Person> = close.iter().chain(&strangers).cloned().collect();
    let other: Vec<Person> = people
        .iter()
        .filter(|p| {
            !shown
                .iter()
                .any(|s| s.key == p.key && s.companion == p.companion)
        })
        .cloned()
        .collect();
    VisitView {
        key: visit_key(visit),
        visit: visit.clone(),
        duration_ms,
        people_count: people.len(),
        friend_count: close.len(),
        shown_people: shown,
        other_people: other,
        brief: close.is_empty()
            && photo_count == 0
            && (duration_ms < BRIEF_VISIT_MS
                || (!home_world_id.is_empty() && visit.world_id == home_world_id)),
    }
}

/// `summarizeJourneyDay`: the distinct worlds and friends of a day.
pub fn summarize_day(
    visits: &[ActivityJourneyVisit],
    favorites: &HashSet<String>,
) -> (usize, usize) {
    let mut worlds: HashSet<&str> = HashSet::new();
    let mut friends: HashSet<&str> = HashSet::new();
    for visit in visits {
        worlds.insert(if visit.world_id.is_empty() {
            &visit.location
        } else {
            &visit.world_id
        });
        for c in &visit.companions {
            if !c.user_id.is_empty() && (c.is_friend || favorites.contains(&c.user_id)) {
                friends.insert(&c.user_id);
            }
        }
    }
    (worlds.len(), friends.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn companion(id: &str, name: &str, friend: bool) -> ActivityJourneyCompanion {
        ActivityJourneyCompanion {
            user_id: id.into(),
            display_name: name.into(),
            is_friend: friend,
            shared_ms: 1000,
        }
    }

    fn visit(location: &str, start: i64, end: i64) -> ActivityJourneyVisit {
        ActivityJourneyVisit {
            location: location.into(),
            world_id: location.split(':').next().unwrap_or("").into(),
            world_name: "W".into(),
            start_ms: start,
            end_ms: end,
            ..ActivityJourneyVisit::default()
        }
    }

    const LIMITS: DensityLimits = DensityLimits {
        strangers: 2,
        photos: 3,
    };

    #[test]
    fn normalizes_stored_choices() {
        assert_eq!(normalize_mode(Some("journey")), PageMode::Journey);
        assert_eq!(normalize_mode(Some("x")), PageMode::Overview);
        assert_eq!(normalize_mode(None), PageMode::Overview);
        assert_eq!(normalize_density(Some("dense")), Density::Dense);
        assert_eq!(normalize_density(Some("compact")), Density::Compact);
        assert_eq!(normalize_density(Some("?")), Density::Standard);
        assert_eq!(Density::Standard.limits().strangers, 4);
        assert_eq!(Density::Dense.limits().photos, 3);
    }

    #[test]
    fn day_bounds_span_a_local_day() {
        let (from, to) = day_bounds("2024-03-05");
        assert!(to > from);
        // A day, give or take a daylight saving shift.
        let len = to - from;
        assert!((23 * 3_600_000..=25 * 3_600_000).contains(&len));
        assert_eq!(local_day_key_of(from), "2024-03-05");
        assert_eq!(local_day_key_of(to - 1), "2024-03-05");
        assert_eq!(local_day_key_of(to), "2024-03-06");
    }

    #[test]
    fn days_in_range_filters_and_sorts_newest_first() {
        let days: Vec<String> = ["2024-03-01", "2024-03-03", "2024-03-02"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            days_in_range(&days, None, None),
            ["2024-03-03", "2024-03-02", "2024-03-01"]
        );
        let from = day_bounds("2024-03-02").0;
        let to = day_bounds("2024-03-02").1 - 1;
        assert_eq!(days_in_range(&days, Some(from), Some(to)), ["2024-03-02"]);
        // A range starting at a day's end skips that day.
        let after = day_bounds("2024-03-03").0;
        assert_eq!(days_in_range(&days, Some(after), None), ["2024-03-03"]);
    }

    #[test]
    fn page_window_covers_a_page_of_days() {
        let days: Vec<String> = (1..=10).rev().map(|d| format!("2024-03-{d:02}")).collect();
        let (from, to) = page_window(&days, 0, None, None).unwrap();
        assert_eq!(from, day_bounds("2024-03-04").0);
        assert_eq!(to, day_bounds("2024-03-10").1);
        let (from, to) = page_window(&days, 7, None, None).unwrap();
        assert_eq!(from, day_bounds("2024-03-01").0);
        assert_eq!(to, day_bounds("2024-03-03").1);
        assert!(page_window(&days, 10, None, None).is_none());
        assert!(page_window(&days, 99, None, None).is_none());
        // The range trims the window; its end is inclusive.
        let lo = day_bounds("2024-03-06").0 + 5;
        let hi = day_bounds("2024-03-08").0 + 7;
        let (from, to) = page_window(&days, 0, Some(lo), Some(hi)).unwrap();
        assert_eq!((from, to), (lo, hi + 1));
    }

    #[test]
    fn merging_dedupes_by_key_and_sorts_newest_first() {
        let a = visit("wrld_a:1", 100, 200);
        let b = visit("wrld_b:1", 300, 400);
        let mut a2 = a.clone();
        a2.end_ms = 250;
        let merged = merge_visits(&[a.clone(), b.clone()], &[a2.clone()]);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].start_ms, 300);
        assert_eq!(merged[1].end_ms, 250);
    }

    #[test]
    fn grouping_splits_on_local_days() {
        let (d1, d2) = (day_bounds("2024-03-05").0, day_bounds("2024-03-06").0);
        let visits = vec![
            visit("wrld_a:1", d2 + 5000, d2 + 6000),
            visit("wrld_b:1", d2 + 1000, d2 + 2000),
            visit("wrld_c:1", d1 + 1000, d1 + 2000),
        ];
        let groups = group_by_day(&visits);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].0, "2024-03-06");
        assert_eq!(groups[0].1.len(), 2);
        assert_eq!(groups[1].0, "2024-03-05");
    }

    #[test]
    fn visit_view_separates_close_strangers_and_others() {
        let mut v = visit("wrld_a:1", 0, 10 * 60_000);
        v.companions = vec![
            companion("usr_f", "Friend", true),
            companion("usr_v", "Fav", false),
            companion("usr_1", "S1", false),
            companion("usr_2", "S2", false),
            companion("", "S3", false),
        ];
        let favorites: HashSet<String> = ["usr_v".to_string()].into();
        let view = build_visit_view(&v, &favorites, 0, "", LIMITS);
        assert_eq!(view.people_count, 5);
        assert_eq!(view.friend_count, 2);
        let shown: Vec<&str> = view.shown_people.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(shown, ["usr_f", "usr_v", "usr_1", "usr_2"]);
        assert!(view.shown_people[1].is_favorite);
        let other: Vec<&str> = view.other_people.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(other, ["name:S3"]);
        assert!(!view.brief);
        assert_eq!(view.duration_ms, 10 * 60_000);
    }

    #[test]
    fn big_instances_show_only_close_people() {
        let mut v = visit("wrld_a:1", 0, 60_000);
        v.companions = (0..11)
            .map(|i| companion(&format!("usr_{i}"), "N", i == 0))
            .collect();
        let view = build_visit_view(&v, &HashSet::new(), 0, "", LIMITS);
        assert_eq!(view.shown_people.len(), 1);
        assert_eq!(view.other_people.len(), 10);
    }

    #[test]
    fn brief_visits_are_short_or_home_with_no_friends_or_photos() {
        let short = visit("wrld_a:1", 0, 60_000);
        assert!(build_visit_view(&short, &HashSet::new(), 0, "", LIMITS).brief);
        assert!(!build_visit_view(&short, &HashSet::new(), 1, "", LIMITS).brief);
        let long = visit("wrld_a:1", 0, 3_600_000);
        assert!(!build_visit_view(&long, &HashSet::new(), 0, "", LIMITS).brief);
        assert!(build_visit_view(&long, &HashSet::new(), 0, "wrld_a", LIMITS).brief);
        let mut with_friend = visit("wrld_a:1", 0, 60_000);
        with_friend.companions = vec![companion("usr_f", "F", true)];
        assert!(!build_visit_view(&with_friend, &HashSet::new(), 0, "", LIMITS).brief);
        let negative = visit("wrld_a:1", 500, 100);
        assert_eq!(
            build_visit_view(&negative, &HashSet::new(), 0, "", LIMITS).duration_ms,
            0
        );
    }

    #[test]
    fn day_summary_counts_distinct_worlds_and_close_people() {
        let mut a = visit("wrld_a:1", 0, 10);
        a.companions = vec![
            companion("usr_f", "F", true),
            companion("usr_s", "S", false),
        ];
        let mut b = visit("wrld_a:2", 20, 30);
        b.companions = vec![
            companion("usr_f", "F", true),
            companion("usr_v", "V", false),
        ];
        let mut c = visit("wrld_b:1", 40, 50);
        c.world_id = String::new();
        let favorites: HashSet<String> = ["usr_v".to_string()].into();
        // The first two share a world; the third has none, so its
        // location counts.
        assert_eq!(summarize_day(&[a, b, c], &favorites), (2, 2));
    }
}
