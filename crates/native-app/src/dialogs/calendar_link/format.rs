//! The pure parts of the instance calendar link dialog and event card:
//! `linkableCalendarEvents` (`InstanceCalendarLinkDialog.tsx`) and the
//! `groupEventFormat.ts` helpers (`getEventId`, `formatEventRange`,
//! `eventStatus`, `humanize`) over the raw event records.
// Wired by `entity/instance.rs`' calendar marker (see the hand-off notes).

pub use crate::entity::group_event::{
    event_id, event_status, format_event_range, humanize, s, time_ms, EventStatus,
};
use serde_json::Value;

/// `LINK_WINDOW_MS`.
const LINK_WINDOW_MS: i64 = 6 * 60 * 60 * 1000;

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
