//! `groupEventForm.ts`: the group event editor's form model: the defaults
//! for a new event, the form of an existing event, the validation errors
//! and the request body (`GroupCalendarEventMutation`). No UI here;
//! [`super::event_editor`] draws it.
//!
//! The `datetime-local` fields are `YYYY-MM-DDTHH:MM` strings in the
//! system zone, as the web inputs hold them.

use chrono::{Local, NaiveDateTime, TimeZone, Utc};
use serde_json::Value;
use vrcx_0_contracts::vrchat_requests::{
    GroupCalendarEventAccessType, GroupCalendarEventMutation, GroupCalendarRecurrence,
    GroupCalendarRecurrenceEnd, GroupCalendarRecurrenceFrequency,
};

pub const GROUP_EVENT_CATEGORIES: [&str; 13] = [
    "arts",
    "avatars",
    "dance",
    "education",
    "exploration",
    "film_media",
    "gaming",
    "hangout",
    "music",
    "other",
    "performance",
    "roleplaying",
    "wellness",
];

pub const GROUP_EVENT_PLATFORMS: [&str; 3] = ["standalonewindows", "android", "ios"];

pub const GROUP_EVENT_WEEKDAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];

pub const GROUP_EVENT_TITLE_MAX: usize = 64;
pub const GROUP_EVENT_DESCRIPTION_MAX: usize = 1024;
pub const GROUP_EVENT_TAG_LIMIT: usize = 5;
pub const GROUP_EVENT_LANGUAGE_LIMIT: usize = 3;
pub const GROUP_EVENT_MINUTES_MAX: f64 = 60.;

const WEEKDAYS: [&str; 5] = ["MO", "TU", "WE", "TH", "FR"];
const WEEKEND: [&str; 2] = ["SA", "SU"];

/// `GroupEventMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Create,
    Edit,
}

/// `GroupEventRepeat`: `none` or a recurrence frequency.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repeat {
    None,
    Weekly,
    Monthly,
    Yearly,
}

impl Repeat {
    pub fn key(self) -> &'static str {
        match self {
            Repeat::None => "none",
            Repeat::Weekly => "weekly",
            Repeat::Monthly => "monthly",
            Repeat::Yearly => "yearly",
        }
    }

    fn frequency(self) -> Option<GroupCalendarRecurrenceFrequency> {
        match self {
            Repeat::None => None,
            Repeat::Weekly => Some(GroupCalendarRecurrenceFrequency::Weekly),
            Repeat::Monthly => Some(GroupCalendarRecurrenceFrequency::Monthly),
            Repeat::Yearly => Some(GroupCalendarRecurrenceFrequency::Yearly),
        }
    }
}

/// `GroupEventWeeklyPattern`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeeklyPattern {
    EveryWeek,
    Weekdays,
    Weekend,
    Custom,
}

impl WeeklyPattern {
    pub fn key(self) -> &'static str {
        match self {
            WeeklyPattern::EveryWeek => "every_week",
            WeeklyPattern::Weekdays => "weekdays",
            WeeklyPattern::Weekend => "weekend",
            WeeklyPattern::Custom => "custom",
        }
    }
}

/// `GroupEventRepeatEnd`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepeatEnd {
    Never,
    AfterOccurrences,
    AfterDate,
}

impl RepeatEnd {
    pub fn key(self) -> &'static str {
        match self {
            RepeatEnd::Never => "never",
            RepeatEnd::AfterOccurrences => "afterOccurrences",
            RepeatEnd::AfterDate => "afterDate",
        }
    }
}

/// `GroupEventForm`. The numbers are `f64` because the web inputs can
/// hold `NaN` (an empty or unparsable field), which the validation rejects.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupEventForm {
    pub mode: Mode,
    pub event_id: String,
    pub is_series_occurrence: bool,
    pub had_recurrence: bool,
    pub title: String,
    pub description: String,
    pub starts_at: String,
    pub ends_at: String,
    pub access_type: GroupCalendarEventAccessType,
    pub category: String,
    pub tags: String,
    pub languages: Vec<String>,
    pub platforms: Vec<String>,
    pub role_ids: Vec<String>,
    pub image_id: String,
    pub send_creation_notification: bool,
    pub host_early_join_minutes: f64,
    pub guest_early_join_minutes: f64,
    pub close_instance_after_end_minutes: f64,
    pub repeat: Repeat,
    pub interval: f64,
    pub weekly_pattern: WeeklyPattern,
    pub custom_days: Vec<String>,
    pub repeat_end: RepeatEnd,
    pub occurrence_count: f64,
    pub repeat_end_date: String,
}

/// `GroupEventFormError`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormError {
    Title,
    Description,
    Dates,
    DateRange,
    StartInPast,
    Minutes,
}

const INPUT_FORMAT: &str = "%Y-%m-%dT%H:%M";

/// `toLocalDateTimeInput` for an instant in ms.
fn local_input_from_ms(ms: i64) -> String {
    Utc.timestamp_millis_opt(ms)
        .single()
        .map(|t| t.with_timezone(&Local).format(INPUT_FORMAT).to_string())
        .unwrap_or_default()
}

/// `toLocalDateTimeInput` for an ISO date string; empty when invalid.
pub fn to_local_date_time_input(value: &str) -> String {
    match parse_instant_ms(value) {
        Some(ms) => local_input_from_ms(ms),
        None => String::new(),
    }
}

/// `Date.parse`: an ISO string with an offset (an instant), or a local
/// `YYYY-MM-DDTHH:MM[:SS]` (the system zone).
fn parse_instant_ms(value: &str) -> Option<i64> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if let Ok(t) = chrono::DateTime::parse_from_rfc3339(value) {
        return Some(t.timestamp_millis());
    }
    local_input_ms(value)
}

/// `localInputMs`: a `datetime-local` value as ms, `None` when empty or
/// invalid (`NaN`).
pub fn local_input_ms(value: &str) -> Option<i64> {
    let value = value.trim();
    let naive = NaiveDateTime::parse_from_str(value, INPUT_FORMAT)
        .or_else(|_| NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S"))
        .or_else(|_| NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f"))
        .ok()?;
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|t| t.timestamp_millis())
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn minutes(value: Option<&Value>, fallback: f64) -> f64 {
    value
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .unwrap_or(fallback)
}

fn weekly_pattern_for(days: &[String]) -> WeeklyPattern {
    if days.is_empty() {
        return WeeklyPattern::EveryWeek;
    }
    let mut sorted: Vec<&str> = days.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    fn canon<'a>(list: &[&'a str]) -> Vec<&'a str> {
        let mut list = list.to_vec();
        list.sort_unstable();
        list
    }
    if sorted == canon(&WEEKDAYS) {
        WeeklyPattern::Weekdays
    } else if sorted == canon(&WEEKEND) {
        WeeklyPattern::Weekend
    } else {
        WeeklyPattern::Custom
    }
}

fn str_of<'a>(v: Option<&'a Value>, key: &str) -> &'a str {
    v.and_then(|v| v.get(key))
        .and_then(Value::as_str)
        .unwrap_or("")
}

/// `createGroupEventForm`: the next full hour, for two hours.
pub fn create_group_event_form(now_ms: i64) -> GroupEventForm {
    let now = Utc
        .timestamp_millis_opt(now_ms)
        .single()
        .unwrap_or_else(Utc::now)
        .with_timezone(&Local)
        .naive_local();
    let hour = now
        .date()
        .and_hms_opt(chrono::Timelike::hour(&now), 0, 0)
        .unwrap_or(now);
    let start = hour + chrono::Duration::hours(1);
    let end = start + chrono::Duration::hours(2);
    GroupEventForm {
        mode: Mode::Create,
        event_id: String::new(),
        is_series_occurrence: false,
        had_recurrence: false,
        title: String::new(),
        description: String::new(),
        starts_at: start.format(INPUT_FORMAT).to_string(),
        ends_at: end.format(INPUT_FORMAT).to_string(),
        access_type: GroupCalendarEventAccessType::Group,
        category: "other".into(),
        tags: String::new(),
        languages: Vec::new(),
        platforms: Vec::new(),
        role_ids: Vec::new(),
        image_id: String::new(),
        send_creation_notification: false,
        host_early_join_minutes: 60.,
        guest_early_join_minutes: 5.,
        close_instance_after_end_minutes: 5.,
        repeat: Repeat::None,
        interval: 1.,
        weekly_pattern: WeeklyPattern::EveryWeek,
        custom_days: vec!["SA".into()],
        repeat_end: RepeatEnd::Never,
        occurrence_count: 1.,
        repeat_end_date: String::new(),
    }
}

/// `groupEventFormFromEvent`.
pub fn group_event_form_from_event(event: &Value) -> GroupEventForm {
    let base = create_group_event_form(Utc::now().timestamp_millis());
    let e = Some(event);
    let recurrence = event.get("recurrence").filter(|r| r.is_object());
    let frequency = match str_of(recurrence, "frequency") {
        "weekly" => Some(Repeat::Weekly),
        "monthly" => Some(Repeat::Monthly),
        "yearly" => Some(Repeat::Yearly),
        _ => None,
    };
    let end = recurrence
        .and_then(|r| r.get("end"))
        .filter(|r| r.is_object());
    let days = string_list(recurrence.and_then(|r| r.get("daysOfWeek")));
    let event_id = {
        let own = str_of(e, "id");
        if own.is_empty() {
            str_of(e, "eventId")
        } else {
            own
        }
    };
    let count = end
        .and_then(|e| e.get("count"))
        .and_then(Value::as_f64)
        .filter(|n| *n > 0.);
    let repeat_end = match str_of(end, "type") {
        "afterOccurrences" => RepeatEnd::AfterOccurrences,
        "afterDate" => RepeatEnd::AfterDate,
        _ => RepeatEnd::Never,
    };
    GroupEventForm {
        mode: Mode::Edit,
        event_id: event_id.to_string(),
        is_series_occurrence: !str_of(e, "seriesId").is_empty(),
        had_recurrence: frequency.is_some(),
        title: str_of(e, "title").to_string(),
        description: str_of(e, "description").to_string(),
        starts_at: to_local_date_time_input(str_of(e, "startsAt")),
        ends_at: to_local_date_time_input(str_of(e, "endsAt")),
        access_type: if str_of(e, "accessType") == "public" {
            GroupCalendarEventAccessType::Public
        } else {
            GroupCalendarEventAccessType::Group
        },
        category: {
            let own = str_of(e, "category");
            if own.is_empty() { "other" } else { own }.to_string()
        },
        tags: string_list(event.get("tags")).join(", "),
        languages: string_list(event.get("languages")),
        platforms: string_list(event.get("platforms")),
        role_ids: string_list(event.get("roleIds")),
        image_id: str_of(e, "imageId").to_string(),
        host_early_join_minutes: minutes(
            event.get("hostEarlyJoinMinutes"),
            base.host_early_join_minutes,
        ),
        guest_early_join_minutes: minutes(
            event.get("guestEarlyJoinMinutes"),
            base.guest_early_join_minutes,
        ),
        close_instance_after_end_minutes: minutes(
            event.get("closeInstanceAfterEndMinutes"),
            base.close_instance_after_end_minutes,
        ),
        repeat: frequency.unwrap_or(Repeat::None),
        interval: recurrence
            .and_then(|r| r.get("interval"))
            .and_then(Value::as_f64)
            .filter(|n| *n > 0.)
            .unwrap_or(1.),
        weekly_pattern: weekly_pattern_for(&days),
        custom_days: if days.is_empty() {
            base.custom_days
        } else {
            days
        },
        repeat_end,
        occurrence_count: count.unwrap_or(1.),
        repeat_end_date: end
            .and_then(|e| e.get("date"))
            .and_then(Value::as_str)
            .map(to_local_date_time_input)
            .unwrap_or_default(),
        send_creation_notification: false,
    }
}

/// `groupEventFormErrors`.
pub fn group_event_form_errors(form: &GroupEventForm, now_ms: i64) -> Vec<FormError> {
    let mut errors = Vec::new();
    if form.title.trim().is_empty() {
        errors.push(FormError::Title);
    }
    if form.description.trim().is_empty() {
        errors.push(FormError::Description);
    }
    match (
        local_input_ms(&form.starts_at),
        local_input_ms(&form.ends_at),
    ) {
        (Some(start), Some(end)) => {
            if end <= start {
                errors.push(FormError::DateRange);
            }
            if form.mode == Mode::Create && start <= now_ms {
                errors.push(FormError::StartInPast);
            }
        }
        _ => errors.push(FormError::Dates),
    }
    let bad = |value: f64| {
        !(value.is_finite() && value.fract() == 0.)
            || !(0. ..=GROUP_EVENT_MINUTES_MAX).contains(&value)
    };
    if [
        form.host_early_join_minutes,
        form.guest_early_join_minutes,
        form.close_instance_after_end_minutes,
    ]
    .into_iter()
    .any(bad)
    {
        errors.push(FormError::Minutes);
    }
    errors
}

/// `groupEventTags`: up to five comma-separated tags.
pub fn group_event_tags(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .take(GROUP_EVENT_TAG_LIMIT)
        .map(str::to_string)
        .collect()
}

fn group_event_days(form: &GroupEventForm) -> Vec<String> {
    match form.weekly_pattern {
        WeeklyPattern::Weekdays => WEEKDAYS.iter().map(|d| d.to_string()).collect(),
        WeeklyPattern::Weekend => WEEKEND.iter().map(|d| d.to_string()).collect(),
        WeeklyPattern::Custom => form.custom_days.clone(),
        WeeklyPattern::EveryWeek => Vec::new(),
    }
}

/// `Math.max(1, Math.trunc(value) || 1)`.
fn at_least_one(value: f64) -> u32 {
    let truncated = if value.is_finite() { value.trunc() } else { 0. };
    let value = if truncated == 0. { 1. } else { truncated };
    value.clamp(1., f64::from(u32::MAX)) as u32
}

fn group_event_recurrence(
    form: &GroupEventForm,
    timezone: &str,
) -> Option<GroupCalendarRecurrence> {
    if form.is_series_occurrence {
        return None;
    }
    let frequency = form.repeat.frequency()?;
    Some(GroupCalendarRecurrence {
        frequency,
        interval: at_least_one(form.interval),
        timezone: timezone.to_string(),
        days_of_week: if form.repeat == Repeat::Weekly {
            group_event_days(form)
        } else {
            Vec::new()
        },
        end: match form.repeat_end {
            RepeatEnd::AfterOccurrences => Some(GroupCalendarRecurrenceEnd::AfterOccurrences {
                count: at_least_one(form.occurrence_count),
            }),
            RepeatEnd::AfterDate if !form.repeat_end_date.is_empty() => {
                Some(GroupCalendarRecurrenceEnd::AfterDate {
                    date: form.repeat_end_date.clone(),
                })
            }
            _ => None,
        },
    })
}

/// `new Date(value).toISOString()`.
fn iso_string(value: &str) -> Result<String, String> {
    let ms = local_input_ms(value).ok_or_else(|| "Invalid time value".to_string())?;
    Utc.timestamp_millis_opt(ms)
        .single()
        .map(|t| t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
        .ok_or_else(|| "Invalid time value".to_string())
}

fn minutes_u32(value: f64) -> u32 {
    if value.is_finite() && value > 0. {
        value as u32
    } else {
        0
    }
}

/// `groupEventMutation`: the request body, `Err` for a date that does not
/// parse (`toISOString` throws).
pub fn group_event_mutation(
    form: &GroupEventForm,
    timezone: &str,
) -> Result<GroupCalendarEventMutation, String> {
    Ok(GroupCalendarEventMutation {
        title: form.title.trim().to_string(),
        description: form.description.trim().to_string(),
        starts_at: iso_string(&form.starts_at)?,
        ends_at: iso_string(&form.ends_at)?,
        category: form.category.clone(),
        access_type: form.access_type,
        tags: group_event_tags(&form.tags),
        languages: form
            .languages
            .iter()
            .take(GROUP_EVENT_LANGUAGE_LIMIT)
            .cloned()
            .collect(),
        platforms: form.platforms.clone(),
        role_ids: form.role_ids.clone(),
        image_id: if form.image_id.is_empty() {
            None
        } else {
            Some(form.image_id.clone())
        },
        send_creation_notification: form.mode == Mode::Create && form.send_creation_notification,
        host_early_join_minutes: minutes_u32(form.host_early_join_minutes),
        guest_early_join_minutes: minutes_u32(form.guest_early_join_minutes),
        close_instance_after_end_minutes: minutes_u32(form.close_instance_after_end_minutes),
        recurrence: group_event_recurrence(form, timezone),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `new Date(2026, 9, 21, 12, 30)` in the system zone.
    fn now() -> i64 {
        let naive = chrono::NaiveDate::from_ymd_opt(2026, 10, 21)
            .unwrap()
            .and_hms_opt(12, 30, 0)
            .unwrap();
        Local
            .from_local_datetime(&naive)
            .earliest()
            .unwrap()
            .timestamp_millis()
    }

    fn input(h: u32, m: u32) -> String {
        chrono::NaiveDate::from_ymd_opt(2026, 10, 21)
            .unwrap()
            .and_hms_opt(h, m, 0)
            .unwrap()
            .format(INPUT_FORMAT)
            .to_string()
    }

    #[test]
    fn starts_a_new_event_at_the_next_full_hour_for_two_hours() {
        let form = create_group_event_form(now());
        assert_eq!(form.starts_at, input(13, 0));
        assert_eq!(form.ends_at, input(15, 0));
        assert_eq!(
            group_event_form_errors(&form, now()),
            vec![FormError::Title, FormError::Description]
        );
    }

    #[test]
    fn rejects_past_starts_only_when_creating_and_inverted_ranges_always() {
        let form = GroupEventForm {
            title: "Meetup".into(),
            description: "Hang out".into(),
            starts_at: input(11, 0),
            ends_at: input(10, 0),
            ..create_group_event_form(now())
        };
        assert_eq!(
            group_event_form_errors(&form, now()),
            vec![FormError::DateRange, FormError::StartInPast]
        );
        let edit = GroupEventForm {
            mode: Mode::Edit,
            ..form.clone()
        };
        assert_eq!(
            group_event_form_errors(&edit, now()),
            vec![FormError::DateRange]
        );
        let long = GroupEventForm {
            host_early_join_minutes: 61.,
            ..form
        };
        assert!(group_event_form_errors(&long, now()).contains(&FormError::Minutes));
    }

    #[test]
    fn builds_the_request_body_with_trimmed_text_capped_tags_and_a_weekly_series() {
        let form = GroupEventForm {
            title: " Meetup ".into(),
            description: " Hang out ".into(),
            tags: "a, b,, c, d, e, f".into(),
            languages: ["eng", "jpn", "kor", "deu"].map(String::from).to_vec(),
            send_creation_notification: true,
            repeat: Repeat::Weekly,
            interval: 2.,
            weekly_pattern: WeeklyPattern::Weekend,
            repeat_end: RepeatEnd::AfterOccurrences,
            occurrence_count: 4.,
            ..create_group_event_form(now())
        };
        let mutation = group_event_mutation(&form, "Asia/Tokyo").unwrap();
        assert_eq!(mutation.title, "Meetup");
        assert_eq!(mutation.description, "Hang out");
        assert_eq!(mutation.tags, vec!["a", "b", "c", "d", "e"]);
        assert_eq!(mutation.languages, vec!["eng", "jpn", "kor"]);
        assert_eq!(mutation.image_id, None);
        assert!(mutation.send_creation_notification);
        assert_eq!(
            mutation.recurrence,
            Some(GroupCalendarRecurrence {
                frequency: GroupCalendarRecurrenceFrequency::Weekly,
                interval: 2,
                timezone: "Asia/Tokyo".into(),
                days_of_week: vec!["SA".into(), "SU".into()],
                end: Some(GroupCalendarRecurrenceEnd::AfterOccurrences { count: 4 }),
            })
        );
        assert_eq!(
            local_input_ms(&form.starts_at).map(local_input_from_ms),
            Some(form.starts_at.clone())
        );
        assert!(mutation.starts_at.ends_with('Z'));
    }

    #[test]
    fn edits_an_existing_occurrence_without_resending_notifications_or_recurrence() {
        let form = group_event_form_from_event(&json!({
            "id": "gcal_1",
            "seriesId": "gcal_parent",
            "title": "Meetup",
            "description": "Hang out",
            "startsAt": "2026-10-22T10:00:00.000Z",
            "endsAt": "2026-10-22T12:00:00.000Z",
            "accessType": "public",
            "category": "music",
            "tags": ["live"],
            "recurrence": { "frequency": "weekly", "interval": 1, "daysOfWeek": [] },
        }));
        assert_eq!(form.mode, Mode::Edit);
        assert_eq!(form.event_id, "gcal_1");
        assert!(form.is_series_occurrence);
        assert_eq!(form.access_type, GroupCalendarEventAccessType::Public);
        assert_eq!(form.category, "music");
        assert_eq!(form.tags, "live");
        assert_eq!(form.repeat, Repeat::Weekly);
        assert_eq!(form.weekly_pattern, WeeklyPattern::EveryWeek);
        let mutation = group_event_mutation(
            &GroupEventForm {
                send_creation_notification: true,
                ..form
            },
            "UTC",
        )
        .unwrap();
        assert!(!mutation.send_creation_notification);
        assert_eq!(mutation.recurrence, None);
    }

    #[test]
    fn weekly_patterns_are_read_from_the_days() {
        let days = |d: &[&str]| d.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(weekly_pattern_for(&days(&[])), WeeklyPattern::EveryWeek);
        assert_eq!(
            weekly_pattern_for(&days(&["FR", "MO", "TU", "WE", "TH"])),
            WeeklyPattern::Weekdays
        );
        assert_eq!(
            weekly_pattern_for(&days(&["SU", "SA"])),
            WeeklyPattern::Weekend
        );
        assert_eq!(weekly_pattern_for(&days(&["MO"])), WeeklyPattern::Custom);
    }
}
