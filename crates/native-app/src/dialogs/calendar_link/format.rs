//! The pure parts of the instance calendar link dialog and event card:
//! `linkableCalendarEvents` (`InstanceCalendarLinkDialog.tsx`) and the
//! `groupEventFormat.ts` helpers (`getEventId`, `formatEventRange`,
//! `eventStatus`, `humanize`) over the raw event records.
// Wired by `entity/instance.rs`' calendar marker (see the hand-off notes).

use serde_json::Value;
use vrcx_0_native_kit::dates::{
    format_date_time, local, parse_date, DateOptions, DatePrefs, MonthStyle, Numeric, TextStyle,
};

/// `LINK_WINDOW_MS`.
const LINK_WINDOW_MS: i64 = 6 * 60 * 60 * 1000;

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

/// The instant in ms, if valid.
pub fn time_ms(value: &str) -> Option<i64> {
    if value.is_empty() {
        return None;
    }
    parse_date(value).map(|ts| ts.as_millisecond())
}

/// `linkableCalendarEvents`: the events within six hours of `now_ms`
/// (started no later than six hours ahead, ended no earlier than six
/// hours ago), by start time.
pub fn linkable_calendar_events(events: &[Value], now_ms: i64) -> Vec<Value> {
    let mut rows: Vec<(i64, Value)> = events
        .iter()
        .filter_map(|event| {
            let starts = time_ms(s(Some(event), "startsAt"))?;
            let ends = time_ms(s(Some(event), "endsAt"))?;
            (starts <= now_ms + LINK_WINDOW_MS && ends >= now_ms - LINK_WINDOW_MS)
                .then(|| (starts, event.clone()))
        })
        .collect();
    rows.sort_by_key(|(starts, _)| *starts);
    rows.into_iter().map(|(_, event)| event).collect()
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

/// `humanize`.
pub fn humanize(value: &str) -> String {
    let text = value.trim().replace('_', " ");
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HOUR_MS: i64 = 60 * 60 * 1000;

    #[test]
    fn keeps_events_within_six_hours_of_now_ordered_by_start() {
        let now = time_ms("2026-10-21T12:00:00.000Z").unwrap();
        let at = |hours: i64| {
            let secs = (now + hours * HOUR_MS) / 1000;
            chrono::DateTime::from_timestamp(secs, 0)
                .unwrap()
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
        };
        let events = vec![
            json!({ "id": "later", "startsAt": at(5), "endsAt": at(7) }),
            json!({ "id": "ongoing", "startsAt": at(-1), "endsAt": at(1) }),
            json!({ "id": "too-far", "startsAt": at(7), "endsAt": at(8) }),
            json!({ "id": "long-past", "startsAt": at(-9), "endsAt": at(-7) }),
            json!({ "id": "recent", "startsAt": at(-8), "endsAt": at(-5) }),
        ];
        let ids: Vec<String> = linkable_calendar_events(&events, now)
            .iter()
            .map(event_id)
            .collect();
        assert_eq!(ids, ["recent", "ongoing", "later"]);
    }

    #[test]
    fn status_follows_the_event_window() {
        let event =
            json!({ "startsAt": "2026-10-21T12:00:00.000Z", "endsAt": "2026-10-21T13:00:00.000Z" });
        let start = time_ms("2026-10-21T12:00:00.000Z").unwrap();
        assert_eq!(event_status(&event, start - 1), Some(EventStatus::Upcoming));
        assert_eq!(event_status(&event, start), Some(EventStatus::Live));
        assert_eq!(
            event_status(&event, start + HOUR_MS),
            Some(EventStatus::Ended)
        );
        assert_eq!(event_status(&json!({}), start), None);
    }

    #[test]
    fn humanizes_and_reads_ids() {
        assert_eq!(humanize(" group_only "), "Group only");
        assert_eq!(humanize(""), "");
        assert_eq!(event_id(&json!({ "eventId": "cal_x" })), "cal_x");
        assert_eq!(
            event_id(&json!({ "id": "cal_y", "eventId": "cal_x" })),
            "cal_y"
        );
    }
}
