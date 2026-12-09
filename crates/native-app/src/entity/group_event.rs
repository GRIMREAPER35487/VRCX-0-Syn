//! Group calendar events (`groupEventFormat.ts`, `groupCalendarModel.ts`'s
//! event helpers, `GroupEventStatusLabel`): shared by the group dialog's
//! Events tab, the group calendar tool and the instance calendar link.

use std::path::PathBuf;

use gpui::{div, prelude::*, AnyElement, App, FontWeight};
use serde_json::Value;
use vrcx_0_native_kit::dates::{
    format_date_time, format_relative_time, local, parse_date, DateOptions, DatePrefs, MinUnit,
    MonthStyle, Numeric, RelativeStyle, TextStyle,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::user_facing_error;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::theme;

use crate::entity::actions::{copy_text, toast};
use crate::entity::user::image_url;

/// `EVENT_SOON_WINDOW_MS`.
pub const EVENT_SOON_WINDOW_MS: i64 = 24 * 60 * 60 * 1000;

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

/// Whether `event` is followed by the current user (`userInterest`).
pub fn is_followed_by_user(event: &Value) -> bool {
    event
        .get("userInterest")
        .and_then(|u| u.get("isFollowing"))
        .and_then(Value::as_bool)
        == Some(true)
}

/// `GroupEventStatusLabel`.
pub fn status_label(
    event: &Value,
    now: i64,
    hide_distant: bool,
    prefs: &DatePrefs,
    cx: &App,
) -> Option<AnyElement> {
    let p = theme(cx).palette().clone();
    match event_status(event, now)? {
        EventStatus::Live => {
            let online = p.get("status-online");
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(online)
                    .child(div().size(px(6.)).rounded_full().bg(online))
                    .child(t("group_event_hover_card.live", cx))
                    .into_any_element(),
            )
        }
        EventStatus::Upcoming => {
            let start = time_ms(s(Some(event), "startsAt"))?;
            let soon = start - now <= EVENT_SOON_WINDOW_MS;
            if !soon && hide_distant {
                return None;
            }
            let relative = parse_date(&chrono::Utc::now().to_rfc3339())
                .map(|at| {
                    format_relative_time(
                        s(Some(event), "startsAt"),
                        at,
                        &prefs.locale(),
                        RelativeStyle::Long,
                        MinUnit::Second,
                    )
                })
                .unwrap_or_default();
            Some(
                div()
                    .when(soon, |el| el.text_color(p.get("foreground")))
                    .child(t_with(
                        "group_event_hover_card.starts_in",
                        &[("time", relative)],
                        cx,
                    ))
                    .into_any_element(),
            )
        }
        EventStatus::Ended => Some(
            div()
                .child(t("group_event_hover_card.ended", cx))
                .into_any_element(),
        ),
    }
}

/// `copyEventLink`: `vrchatGroupCalendarUrl(groupId, eventId)`.
pub fn copy_event_link(event: &Value, cx: &mut App) {
    let group_id = event_group_id(event);
    let id = event_id(event);
    if group_id.is_empty() || id.is_empty() {
        return;
    }
    let url = format!(
        "https://vrchat.com/home/group/{}/calendar/{}",
        path_segment(&group_id),
        path_segment(&id)
    );
    let message = t("dialog.group_calendar.event_card.copied_event_link", cx);
    copy_text(&url, message, cx);
}

/// `saveCalendarFile(fileName, content)`: a save dialog, then the file.
pub fn save_calendar_file(file_name: String, content: String, cx: &mut App) {
    let directory = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(|home| PathBuf::from(home).join("Downloads"))
        .filter(|dir| dir.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let receiver = cx.prompt_for_new_path(&directory, Some(&file_name));
    cx.spawn(async move |cx| {
        let path = match receiver.await {
            Ok(Ok(Some(path))) => path,
            _ => return,
        };
        cx.update(|cx| {
            if let Err(error) = vrcx_0_host_desktop::calendar::write_calendar_file(&path, &content)
            {
                let fallback = t("host.tools_dialogs.toast.failed_to_save_ics_file", cx);
                toast(
                    ToastKind::Error,
                    user_facing_error(&error.to_string(), &fallback),
                    cx,
                );
            }
        });
    })
    .detach();
}
