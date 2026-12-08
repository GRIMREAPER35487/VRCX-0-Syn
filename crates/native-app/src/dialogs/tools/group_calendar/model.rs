//! The group calendar's pure model: `groupCalendarModel.ts`,
//! `groupEventFormat.ts` and `toolsDialogUtils.ts`'s `selectedDateKey` /
//! `updateArrayValue`, over the raw event records (`Value`).

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{Datelike, Local, NaiveDate};
use serde_json::Value;
use vrcx_0_native_kit::dates::{
    calendar_date_key, format_date_time, local, parse_date, DateOptions, DatePrefs, MonthStyle,
    Numeric, TextStyle,
};

use crate::entity::user::image_url;

/// `EVENT_SOON_WINDOW_MS`.
pub const EVENT_SOON_WINDOW_MS: i64 = 24 * 60 * 60 * 1000;

/// `DATE_KEY_FORMAT`.
const DATE_KEY_FORMAT: &str = "%Y-%m-%d";

/// A string field, empty when missing.
pub fn s<'a>(value: Option<&'a Value>, key: &str) -> &'a str {
    value
        .and_then(|v| v.get(key))
        .and_then(Value::as_str)
        .unwrap_or("")
}

/// `getEventId`.
pub fn event_id(event: &Value) -> String {
    let id = s(Some(event), "id");
    if id.is_empty() {
        s(Some(event), "eventId")
    } else {
        id
    }
    .to_string()
}

/// `getEventGroupId`.
pub fn event_group_id(event: &Value) -> String {
    [
        s(Some(event), "ownerId"),
        s(Some(event), "groupId"),
        s(event.get("group"), "id"),
    ]
    .into_iter()
    .find(|v| !v.is_empty())
    .unwrap_or("")
    .to_string()
}

/// The instant in ms, if valid.
pub fn time_ms(value: &str) -> Option<i64> {
    if value.is_empty() {
        return None;
    }
    parse_date(value).map(|ts| ts.as_millisecond())
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// ------------------------------------------------------------ Date keys

/// `selectedDateKey(new Date())`: today as `yyyy-MM-dd`.
pub fn today_key() -> String {
    Local::now()
        .date_naive()
        .format(DATE_KEY_FORMAT)
        .to_string()
}

/// `dateKeyToLocalDate`: a strict `yyyy-MM-dd` key, else today.
pub fn date_key_to_local_date(key: &str) -> NaiveDate {
    NaiveDate::parse_from_str(key, DATE_KEY_FORMAT)
        .ok()
        .filter(|d| d.format(DATE_KEY_FORMAT).to_string() == key)
        .unwrap_or_else(|| Local::now().date_naive())
}

/// `monthDateFromKey`: the first of the key's month.
pub fn month_date_from_key(key: &str) -> NaiveDate {
    let date = date_key_to_local_date(key);
    date.with_day(1).unwrap_or(date)
}

/// The day's local midnight in milliseconds: the `Date` the web app
/// formats (`dateKeyToLocalDate`), not the UTC midnight a bare key parses as.
pub fn local_midnight_ms(date: NaiveDate) -> f64 {
    use chrono::TimeZone;
    let midnight = date.and_hms_opt(0, 0, 0).unwrap_or_default();
    Local.from_local_datetime(&midnight).earliest().map_or_else(
        || midnight.and_utc().timestamp_millis(),
        |d| d.timestamp_millis(),
    ) as f64
}

/// A day as its `yyyy-MM-dd` key.
pub fn date_key(date: NaiveDate) -> String {
    date.format(DATE_KEY_FORMAT).to_string()
}

/// `formatCalendarRequestDate`: `yyyy-MM-dd'T'HH:mm:ss'Z'` of the local
/// midnight (the `Z` is literal, as the web app sends it).
pub fn format_calendar_request_date(date: NaiveDate) -> String {
    format!("{}T00:00:00Z", date.format(DATE_KEY_FORMAT))
}

/// `calendarDateKey(startsAt, timeZone)`: the day of an event's start in
/// the zone; today when it has none.
pub fn event_date_key(event: &Value, zone: &str) -> String {
    let start = s(Some(event), "startsAt");
    let ts = if start.is_empty() {
        parse_date(&chrono::Utc::now().to_rfc3339())
    } else {
        parse_date(start)
    };
    match ts {
        Some(ts) => calendar_date_key(ts, zone),
        None => today_key(),
    }
}

/// `compareAsc(new Date(a.startsAt || 0), new Date(b.startsAt || 0))`.
fn compare_start(a: &Value, b: &Value) -> Ordering {
    let start = |e: &Value| time_ms(s(Some(e), "startsAt")).unwrap_or(0);
    start(a).cmp(&start(b))
}

/// `buildEventsByDate`.
pub fn build_events_by_date(events: &[Value], zone: &str) -> HashMap<String, Vec<Value>> {
    let mut result: HashMap<String, Vec<Value>> = HashMap::new();
    for event in events {
        result
            .entry(event_date_key(event, zone))
            .or_default()
            .push(event.clone());
    }
    for rows in result.values_mut() {
        rows.sort_by(compare_start);
    }
    result
}

/// `buildFollowedCountByDate`.
pub fn build_followed_count_by_date(
    events: &[Value],
    following: &HashSet<String>,
    zone: &str,
) -> HashMap<String, usize> {
    let mut result = HashMap::new();
    for event in events {
        let id = event_id(event);
        if id.is_empty() || !following.contains(&id) {
            continue;
        }
        *result.entry(event_date_key(event, zone)).or_insert(0) += 1;
    }
    result
}

/// `updateArrayValue` over a set: adds or removes `value`.
pub fn update_set_value(values: &mut HashSet<String>, value: &str, checked: bool) {
    if checked {
        values.insert(value.to_string());
    } else {
        values.remove(value);
    }
}

// ------------------------------------------------------------ Timeline

/// `GANTT_COLORS`: Tailwind's 500 shades.
pub const GANTT_COLORS: [u32; 10] = [
    0x3b82f6, 0x10b981, 0x8b5cf6, 0xf43f5e, 0xf59e0b, 0x06b6d4, 0xf97316, 0xec4899, 0x14b8a6,
    0x6366f1,
];

/// `groupPaletteColor`: the group's index in [`GANTT_COLORS`].
pub fn group_palette_index(group_id: &str) -> usize {
    let mut hash: u32 = 0;
    for unit in group_id.encode_utf16() {
        hash = hash.wrapping_mul(31).wrapping_add(u32::from(unit));
    }
    hash as usize % GANTT_COLORS.len()
}

/// One `GanttEvent`.
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineEvent {
    pub id: String,
    pub title: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub resource_id: String,
    pub color: usize,
    pub data: Value,
}

/// `GroupCalendarTimelineData`: the rows (group id, name) and the events.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TimelineData {
    pub resources: Vec<(String, String)>,
    pub events: Vec<TimelineEvent>,
}

/// `localeCompare`, roughly: case-insensitive, then case.
fn locale_compare(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| b.cmp(a))
}

/// `buildTimelineData`.
pub fn build_timeline_data(
    events: &[Value],
    group_names: &HashMap<String, String>,
    following: &HashSet<String>,
) -> TimelineData {
    struct Group {
        name: String,
        has_followed: bool,
        first_start: i64,
    }
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Group> = HashMap::new();
    let mut timeline = Vec::new();
    for event in events {
        let id = event_id(event);
        let group_id = event_group_id(event);
        let start = time_ms(s(Some(event), "startsAt"));
        let (Some(start), false, false) = (start, id.is_empty(), group_id.is_empty()) else {
            continue;
        };
        let end = time_ms(s(Some(event), "endsAt"))
            .filter(|end| *end >= start)
            .unwrap_or(start);
        let followed = following.contains(&id);
        timeline.push(TimelineEvent {
            title: s(Some(event), "title").to_string(),
            id,
            start_ms: start,
            end_ms: end,
            resource_id: group_id.clone(),
            color: group_palette_index(&group_id),
            data: event.clone(),
        });
        match groups.get_mut(&group_id) {
            Some(group) => {
                group.has_followed |= followed;
                group.first_start = group.first_start.min(start);
            }
            None => {
                order.push(group_id.clone());
                groups.insert(
                    group_id.clone(),
                    Group {
                        name: group_names
                            .get(&group_id)
                            .filter(|n| !n.is_empty())
                            .cloned()
                            .unwrap_or_else(|| group_id.clone()),
                        has_followed: followed,
                        first_start: start,
                    },
                );
            }
        }
    }
    let mut resources: Vec<(String, String)> = order
        .into_iter()
        .map(|id| {
            let g = &groups[&id];
            (id, g.name.clone())
        })
        .collect();
    resources.sort_by(|(a, an), (b, bn)| {
        let (ga, gb) = (&groups[a], &groups[b]);
        gb.has_followed
            .cmp(&ga.has_followed)
            .then(ga.first_start.cmp(&gb.first_start))
            .then_with(|| locale_compare(an, bn))
    });
    TimelineData {
        resources,
        events: timeline,
    }
}

// ------------------------------------------------------------ Series

/// `buildEventSeries`: events with the same group and title (any case,
/// trimmed), in order of first appearance: `(key, events)`.
pub fn build_event_series(events: &[Value]) -> Vec<(String, Vec<Value>)> {
    let mut order: Vec<String> = Vec::new();
    let mut series: HashMap<String, Vec<Value>> = HashMap::new();
    for event in events {
        let key = format!(
            "{}:{}",
            event_group_id(event),
            s(Some(event), "title").trim().to_lowercase()
        );
        if !series.contains_key(&key) {
            order.push(key.clone());
        }
        series.entry(key).or_default().push(event.clone());
    }
    order
        .into_iter()
        .filter_map(|key| series.remove(&key).map(|rows| (key, rows)))
        .collect()
}

/// `weeklySlotStart`: the first start, when every start shares weekday,
/// hour and minute.
pub fn weekly_slot_start(events: &[Value]) -> Option<String> {
    if events.len() < 2 {
        return None;
    }
    let starts: Vec<_> = events
        .iter()
        .map(|e| parse_date(s(Some(e), "startsAt")).map(local))
        .collect();
    let first = starts[0]?;
    starts
        .iter()
        .all(|start| {
            start.is_some_and(|d| {
                d.weekday() == first.weekday()
                    && d.hour() == first.hour()
                    && d.minute() == first.minute()
            })
        })
        .then(|| s(Some(&events[0]), "startsAt").to_string())
}

/// `defaultOccurrenceIndex`.
pub fn default_occurrence_index(events: &[Value], now: i64) -> usize {
    events
        .iter()
        .position(|e| event_status(e, now) != Some(EventStatus::Ended))
        .unwrap_or(events.len().saturating_sub(1))
}

// ------------------------------------------------------------ Event format

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventStatus {
    Live,
    Upcoming,
    Ended,
}

/// `eventStatus`.
pub fn event_status(event: &Value, now: i64) -> Option<EventStatus> {
    let start = time_ms(s(Some(event), "startsAt"))?;
    let finish = time_ms(s(Some(event), "endsAt")).unwrap_or(start);
    Some(if now >= finish {
        EventStatus::Ended
    } else if now >= start {
        EventStatus::Live
    } else {
        EventStatus::Upcoming
    })
}

/// `isCancelledEvent`: `/^\s*[([]?\s*cancell?ed\b/i`.
pub fn is_cancelled(event: &Value) -> bool {
    let title = s(Some(event), "title").to_lowercase();
    let rest = title.trim_start();
    let rest = rest.strip_prefix(['(', '[']).unwrap_or(rest).trim_start();
    rest.strip_prefix("cancelled")
        .or_else(|| rest.strip_prefix("canceled"))
        .is_some_and(|after| {
            !after
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || c == '_')
        })
}

/// `formatEventRange`.
pub fn format_event_range(event: &Value, with_date: bool, prefs: &DatePrefs) -> String {
    let start = s(Some(event), "startsAt");
    if start.is_empty() {
        return String::new();
    }
    let date_time = DateOptions::new()
        .month(MonthStyle::TwoDigit)
        .day(Numeric::TwoDigit)
        .weekday(TextStyle::Short)
        .hour(Numeric::TwoDigit)
        .minute(Numeric::TwoDigit);
    let time = DateOptions::new()
        .hour(Numeric::TwoDigit)
        .minute(Numeric::TwoDigit);
    let first = format_date_time(
        start,
        if with_date { &date_time } else { &time },
        prefs,
        None,
        "",
    );
    let end_value = s(Some(event), "endsAt");
    if end_value.is_empty() {
        return first;
    }
    let same_day = match (parse_date(start), parse_date(end_value)) {
        (Some(a), Some(b)) => local(a).date() == local(b).date(),
        _ => false,
    };
    let end = format_date_time(
        end_value,
        if same_day { &time } else { &date_time },
        prefs,
        None,
        "",
    );
    if end.is_empty() {
        first
    } else {
        format!("{first} - {end}")
    }
}

/// `eventImageUrl`: the event's image, else the group's banner or icon.
pub fn event_image(
    event: &Value,
    group: Option<&Value>,
    resolution: u32,
    endpoint: &str,
) -> String {
    let raw = [
        s(Some(event), "imageUrl"),
        s(Some(event), "thumbnailImageUrl"),
        s(group, "bannerUrl"),
        s(group, "iconUrl"),
    ]
    .into_iter()
    .find(|v| !v.is_empty())
    .unwrap_or("");
    image_url(raw, resolution, endpoint)
}

/// The event's title, or the untitled label's key to show instead.
pub fn event_title(event: &Value) -> Option<&str> {
    Some(s(Some(event), "title").trim()).filter(|t| !t.is_empty())
}

/// `encodeURIComponent`, as `pathSegment` does.
pub fn path_segment(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => (b as char).to_string(),
            other => format!("%{other:02X}"),
        })
        .collect()
}

/// `humanize`.
pub fn humanize(value: &str) -> String {
    let text = value.trim().replace('_', " ");
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// A palette colour of the group.
pub fn group_color(group_id: &str) -> gpui::Hsla {
    gpui::rgb(GANTT_COLORS[group_palette_index(group_id)]).into()
}

/// Whether `event` is followed by the current user (`userInterest`).
pub fn is_followed_by_user(event: &Value) -> bool {
    event
        .get("userInterest")
        .and_then(|u| u.get("isFollowing"))
        .and_then(Value::as_bool)
        == Some(true)
}

/// Events grouped by group for the list view: `(group id, name, events)`
/// sorted by name, filtered by `query`.
#[allow(clippy::type_complexity)]
pub fn events_by_group(
    events: &[Value],
    group_names: &HashMap<String, String>,
    query: &str,
) -> Vec<(String, String, Vec<(String, Vec<Value>)>)> {
    let query = query.trim().to_lowercase();
    let mut order: Vec<String> = Vec::new();
    let mut groups: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for event in events {
        let group_id = event_group_id(event);
        if group_id.is_empty() {
            continue;
        }
        let name = group_names
            .get(&group_id)
            .filter(|n| !n.is_empty())
            .cloned()
            .unwrap_or_else(|| group_id.clone());
        if !query.is_empty()
            && !name.to_lowercase().contains(&query)
            && !s(Some(event), "title").to_lowercase().contains(&query)
            && !s(Some(event), "description")
                .to_lowercase()
                .contains(&query)
        {
            continue;
        }
        if !groups.contains_key(&group_id) {
            order.push(group_id.clone());
        }
        groups.entry(group_id).or_default().push(event.clone());
    }
    let mut result: Vec<_> = order
        .into_iter()
        .map(|group_id| {
            let mut rows = groups.remove(&group_id).unwrap_or_default();
            rows.sort_by(compare_start);
            let name = group_names
                .get(&group_id)
                .filter(|n| !n.is_empty())
                .cloned()
                .unwrap_or_else(|| group_id.clone());
            (group_id, name, build_event_series(&rows))
        })
        .collect();
    result.sort_by(|a, b| locale_compare(&a.1, &b.1));
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ids(rows: &[Value]) -> Vec<String> {
        rows.iter().map(event_id).collect()
    }

    #[test]
    fn date_keys_resolve_in_the_requested_zone() {
        let event = json!({ "startsAt": "2026-01-01T01:30:00.000Z" });
        assert_eq!(event_date_key(&event, "Asia/Tokyo"), "2026-01-01");
        assert_eq!(event_date_key(&event, "America/New_York"), "2025-12-31");
    }

    #[test]
    fn an_invalid_zone_falls_back_to_the_local_day() {
        let event = json!({ "startsAt": "2026-01-01T01:30:00.000Z" });
        let local_key = calendar_date_key(parse_date("2026-01-01T01:30:00.000Z").unwrap(), "");
        assert_eq!(event_date_key(&event, "Invalid/Zone"), local_key);
        assert_eq!(event_date_key(&event, "America/New_York"), "2025-12-31");
    }

    #[test]
    fn date_keys_parse_strictly_and_fall_back_to_today() {
        let today = Local::now().date_naive();
        assert_eq!(date_key(date_key_to_local_date("2026-02-03")), "2026-02-03");
        assert_eq!(date_key_to_local_date("2026-02-30"), today);
        assert_eq!(date_key_to_local_date("2026/02/03"), today);
    }

    #[test]
    fn months_start_on_the_first() {
        assert_eq!(date_key(month_date_from_key("2026-02-18")), "2026-02-01");
        let today = Local::now().date_naive();
        assert_eq!(
            month_date_from_key("bad-date"),
            today.with_day(1).unwrap_or(today)
        );
        assert_eq!(
            format_calendar_request_date(month_date_from_key("2026-02-18")),
            "2026-02-01T00:00:00Z"
        );
    }

    #[test]
    fn events_group_by_zone_date_and_sort_by_start() {
        let late = json!({"id": "evt_late_tokyo", "startsAt": "2026-01-01T03:00:00.000Z"});
        let early = json!({"id": "evt_early_tokyo", "startsAt": "2026-01-01T01:30:00.000Z"});
        let previous = json!({"id": "evt_previous_tokyo", "startsAt": "2025-12-31T14:00:00.000Z"});
        let tokyo = build_events_by_date(
            &[late.clone(), early.clone(), previous.clone()],
            "Asia/Tokyo",
        );
        assert_eq!(tokyo.len(), 2);
        assert_eq!(tokyo["2025-12-31"], vec![previous]);
        assert_eq!(tokyo["2026-01-01"], vec![early.clone(), late]);
        let new_york = build_events_by_date(std::slice::from_ref(&early), "America/New_York");
        assert_eq!(new_york["2025-12-31"], vec![early]);
    }

    #[test]
    fn followed_events_count_by_the_same_date_key() {
        let events = vec![
            json!({"id": "evt_followed_tokyo", "startsAt": "2026-01-01T01:30:00.000Z"}),
            json!({"eventId": "evt_followed_previous", "startsAt": "2025-12-31T14:00:00.000Z"}),
            json!({"id": "evt_unfollowed", "startsAt": "2026-01-01T02:00:00.000Z"}),
            json!({"startsAt": "2026-01-01T03:00:00.000Z"}),
        ];
        let both: HashSet<String> = ["evt_followed_tokyo", "evt_followed_previous"]
            .into_iter()
            .map(String::from)
            .collect();
        let tokyo = build_followed_count_by_date(&events, &both, "Asia/Tokyo");
        assert_eq!(tokyo.len(), 2);
        assert_eq!(tokyo["2025-12-31"], 1);
        assert_eq!(tokyo["2026-01-01"], 1);
        let one: HashSet<String> = ["evt_followed_tokyo".to_string()].into();
        let new_york = build_followed_count_by_date(&events, &one, "America/New_York");
        assert_eq!(new_york.len(), 1);
        assert_eq!(new_york["2025-12-31"], 1);
    }

    #[test]
    fn a_group_keeps_its_palette_colour_and_groups_spread() {
        let indices: Vec<usize> = (0..40)
            .map(|i| group_palette_index(&format!("grp_{i}")))
            .collect();
        let again: Vec<usize> = (0..40)
            .map(|i| group_palette_index(&format!("grp_{i}")))
            .collect();
        assert_eq!(indices, again);
        assert!(indices.iter().collect::<HashSet<_>>().len() > 5);
    }

    #[test]
    fn timeline_rows_put_followed_groups_first_then_the_earliest() {
        let events = vec![
            json!({"id": "evt_late", "ownerId": "grp_a", "title": "Late",
                "startsAt": "2026-10-06T14:00:00.000Z", "endsAt": "2026-10-06T16:00:00.000Z"}),
            json!({"id": "evt_early", "ownerId": "grp_b", "title": "Early",
                "startsAt": "2026-10-06T10:00:00.000Z", "endsAt": "2026-10-06T11:00:00.000Z"}),
            json!({"id": "evt_followed", "ownerId": "grp_c", "title": "Followed",
                "startsAt": "2026-10-06T20:00:00.000Z", "endsAt": "2026-10-07T01:00:00.000Z"}),
        ];
        let names: HashMap<String, String> = [
            ("grp_a".to_string(), "Group A".to_string()),
            ("grp_c".to_string(), "Group C".to_string()),
        ]
        .into();
        let following: HashSet<String> = ["evt_followed".to_string()].into();
        let data = build_timeline_data(&events, &names, &following);
        assert_eq!(
            data.resources,
            vec![
                ("grp_c".to_string(), "Group C".to_string()),
                ("grp_b".to_string(), "grp_b".to_string()),
                ("grp_a".to_string(), "Group A".to_string()),
            ]
        );
        let rows: Vec<(&str, &str, usize)> = data
            .events
            .iter()
            .map(|e| (e.id.as_str(), e.resource_id.as_str(), e.color))
            .collect();
        assert_eq!(
            rows,
            vec![
                ("evt_late", "grp_a", group_palette_index("grp_a")),
                ("evt_early", "grp_b", group_palette_index("grp_b")),
                ("evt_followed", "grp_c", group_palette_index("grp_c")),
            ]
        );
        assert_eq!(
            data.events[2].end_ms,
            time_ms("2026-10-07T01:00:00.000Z").unwrap()
        );
    }

    #[test]
    fn timeline_drops_unusable_events_and_clamps_a_bad_end() {
        let events = vec![
            json!({"ownerId": "grp_a", "startsAt": "2026-10-06T10:00:00.000Z"}),
            json!({"id": "evt_no_group", "startsAt": "2026-10-06T10:00:00.000Z"}),
            json!({"id": "evt_bad_start", "ownerId": "grp_a", "startsAt": "nope"}),
            json!({"id": "evt_bad_end", "ownerId": "grp_a",
                "startsAt": "2026-10-06T10:00:00.000Z", "endsAt": "2026-10-06T09:00:00.000Z"}),
        ];
        let data = build_timeline_data(&events, &HashMap::new(), &HashSet::new());
        assert_eq!(
            data.resources,
            vec![("grp_a".to_string(), "grp_a".to_string())]
        );
        assert_eq!(data.events.len(), 1);
        assert_eq!(data.events[0].id, "evt_bad_end");
        assert_eq!(data.events[0].end_ms, data.events[0].start_ms);
    }

    #[test]
    fn series_group_by_trimmed_case_insensitive_title() {
        let series = build_event_series(&[
            json!({"id": "a1", "ownerId": "grp_a", "title": "Meetup"}),
            json!({"id": "b1", "ownerId": "grp_a", "title": "Other"}),
            json!({"id": "a2", "ownerId": "grp_a", "title": " meetup "}),
            json!({"id": "c1", "ownerId": "grp_b", "title": "Meetup"}),
        ]);
        let ids: Vec<Vec<String>> = series.iter().map(|(_, rows)| ids(rows)).collect();
        assert_eq!(ids, vec![vec!["a1", "a2"], vec!["b1"], vec!["c1"]]);
    }

    #[test]
    fn weekly_slot_needs_one_weekday_and_local_time() {
        let at = |y: i32, m: u32, d: u32, h: u32| {
            use chrono::TimeZone;
            Local
                .with_ymd_and_hms(y, m, d, h, 0, 0)
                .unwrap()
                .to_utc()
                .to_rfc3339()
        };
        let first = at(2026, 10, 4, 21);
        let slot = weekly_slot_start(&[
            json!({ "startsAt": first }),
            json!({ "startsAt": at(2026, 10, 11, 21) }),
            json!({ "startsAt": at(2026, 10, 18, 21) }),
        ]);
        assert_eq!(slot.as_deref(), Some(first.as_str()));
        assert_eq!(
            weekly_slot_start(&[json!({ "startsAt": at(2026, 10, 4, 21) })]),
            None
        );
        assert_eq!(
            weekly_slot_start(&[
                json!({ "startsAt": at(2026, 10, 4, 21) }),
                json!({ "startsAt": at(2026, 10, 5, 21) }),
            ]),
            None
        );
        assert_eq!(
            weekly_slot_start(&[
                json!({ "startsAt": at(2026, 10, 4, 21) }),
                json!({ "startsAt": at(2026, 10, 11, 22) }),
            ]),
            None
        );
    }

    #[test]
    fn the_default_occurrence_is_the_first_one_not_ended() {
        let events = vec![
            json!({"startsAt": "2026-10-04T12:00:00.000Z", "endsAt": "2026-10-04T14:00:00.000Z"}),
            json!({"startsAt": "2026-10-11T12:00:00.000Z", "endsAt": "2026-10-11T14:00:00.000Z"}),
        ];
        let at = |text: &str| time_ms(text).unwrap();
        assert_eq!(
            default_occurrence_index(&events, at("2026-10-04T13:00:00.000Z")),
            0
        );
        assert_eq!(
            default_occurrence_index(&events, at("2026-10-06T00:00:00.000Z")),
            1
        );
        assert_eq!(
            default_occurrence_index(&events, at("2026-10-20T00:00:00.000Z")),
            1
        );
    }

    #[test]
    fn event_status_follows_the_event_window() {
        let event =
            json!({"startsAt": "2026-10-06T12:00:00.000Z", "endsAt": "2026-10-06T14:00:00.000Z"});
        let at = |text: &str| time_ms(text).unwrap();
        assert_eq!(
            event_status(&event, at("2026-10-06T11:00:00.000Z")),
            Some(EventStatus::Upcoming)
        );
        assert_eq!(
            event_status(&event, at("2026-10-06T13:00:00.000Z")),
            Some(EventStatus::Live)
        );
        assert_eq!(
            event_status(&event, at("2026-10-06T14:00:00.000Z")),
            Some(EventStatus::Ended)
        );
        assert_eq!(event_status(&json!({"startsAt": "nope"}), 0), None);
    }

    #[test]
    fn cancelled_titles_start_with_the_marker() {
        for title in [
            "(CANCELLED) Voice Office Hours",
            "[Canceled] Meetup",
            "Cancelled: Movie night",
        ] {
            assert!(is_cancelled(&json!({ "title": title })), "{title}");
        }
        for title in ["Meetup (not cancelled)", "Cancellation policy Q&A"] {
            assert!(!is_cancelled(&json!({ "title": title })), "{title}");
        }
    }

    #[test]
    fn the_list_groups_and_filters_by_name_title_and_description() {
        let events = vec![
            json!({"id": "1", "ownerId": "grp_b", "title": "Movie night", "startsAt": "2026-10-06T10:00:00Z"}),
            json!({"id": "2", "ownerId": "grp_a", "title": "Dance", "description": "movies too", "startsAt": "2026-10-05T10:00:00Z"}),
            json!({"id": "3", "ownerId": "", "title": "No group"}),
        ];
        let names: HashMap<String, String> = [("grp_a".to_string(), "Zed".to_string())].into();
        let all = events_by_group(&events, &names, "");
        let order: Vec<&str> = all.iter().map(|g| g.1.as_str()).collect();
        assert_eq!(order, ["grp_b", "Zed"]);
        let movies = events_by_group(&events, &names, " MOVIE ");
        assert_eq!(movies.len(), 2);
        assert_eq!(events_by_group(&events, &names, "zed").len(), 1);
        assert!(events_by_group(&events, &names, "nothing").is_empty());
    }

    #[test]
    fn local_midnight_stays_on_its_day_in_the_system_zone() {
        for key in ["2026-12-01", "2026-03-29", "2026-10-25", "2027-01-01"] {
            let date = date_key_to_local_date(key);
            let ms = local_midnight_ms(date) as i64;
            let back = chrono::DateTime::from_timestamp_millis(ms)
                .expect("valid")
                .with_timezone(&Local)
                .date_naive();
            assert_eq!(back, date, "{key}");
        }
    }
}
