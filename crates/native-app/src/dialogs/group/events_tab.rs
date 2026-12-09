//! The group dialog's `events` tab: `GroupEventsTab` (`GroupDialogEvents.tsx`:
//! the toolbar, `splitGroupEvents`, the upcoming and past sections of
//! `GroupEventsSection`), its `GroupEventRow` cards
//! (`group-event/GroupEventRow.tsx`, `GroupEventStatusLabel`,
//! `GroupEventHoverCard(Content)`, `groupEventFormat.ts`,
//! `groupCalendarModel.ts`'s `buildEventSeries`, `weeklySlotStart`,
//! `defaultOccurrenceIndex`, `groupEventActions.ts`), over
//! `vrchatToolsRepository.getGroupCalendar` / `getFollowingGroupCalendars` /
//! `followGroupEvent` (`loadGroupEvents`, `loadFollowingGroupEvents`,
//! `toggleGroupEventFollow` in `GroupDialogTabbedView.tsx`). The event
//! editor (`GroupEventEditorDialog`) is [`super::event_editor`]: Create, Edit
//! and Delete open it or its confirm.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, FontWeight, SharedString, Window};
use serde_json::{Map, Value};
use vrcx_0_contracts::vrchat_requests::CalendarListParams;
use vrcx_0_core::entity_profile::replace_bio_symbols;
use vrcx_0_native_kit::components::{icon, spinner_sized, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{
    format_date_time, format_relative_time, local, parse_date, DateOptions, DatePrefs, MinUnit,
    MonthStyle, Numeric, RelativeStyle, TextStyle,
};
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::layout::{user_facing_error, Empty};
use vrcx_0_native_kit::overlay::{hint_tooltip, Align, DropdownMenu, HoverCard, MenuItem, Side};
use vrcx_0_native_kit::page::{
    at_least, toolbar_actions, toolbar_icon_button, toolbar_refresh_button, toolbar_status, MD,
};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text_features, theme};

use super::{response_json, s, GroupDialog};
use crate::entity::actions::{copy_text, toast};
use crate::entity::text::date_prefs;
use crate::entity::user::image_url;

/// `COLLAPSED_CHIP_COUNT`.
const COLLAPSED_CHIP_COUNT: usize = 7;
/// `EVENT_SOON_WINDOW_MS`.
const EVENT_SOON_WINDOW_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Clone, Debug, Default, PartialEq)]
enum Status {
    #[default]
    Idle,
    Running,
    Ready,
    Error,
}

/// This tab's state, kept on the dialog (`GroupDialog::events`).
#[derive(Default)]
pub(super) struct EventsState {
    /// `groupEventsStatus` and `groupEventsError`.
    status: Status,
    error: String,
    /// `groupEvents`, normalised (`normalizeGroupEvent`).
    rows: Vec<Value>,
    /// `groupEventsRequestRef`.
    request: u64,
    /// `followingEventIdsRef` and `groupFollowingRequestRef`.
    following: HashSet<String>,
    following_request: u64,
    /// `GroupEventRow`'s `selectedIndex`, by row key.
    selected: HashMap<String, usize>,
    /// `GroupEventRow`'s `chipsExpanded`, by row key.
    chips_expanded: HashSet<String>,
}

// ------------------------------------------------------------ Data

/// `getEventId`.
fn event_id(event: &Value) -> String {
    let id = s(Some(event), "id");
    if id.is_empty() {
        s(Some(event), "eventId")
    } else {
        id
    }
    .to_string()
}

/// `getEventGroupId`.
fn event_group_id(event: &Value) -> String {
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

fn is_following(event: &Value) -> bool {
    event
        .get("userInterest")
        .and_then(|u| u.get("isFollowing"))
        .and_then(Value::as_bool)
        == Some(true)
}

/// `extractGroupEventRows`.
fn extract_rows(value: &Value) -> Vec<Value> {
    let objects = |rows: &Vec<Value>| -> Vec<Value> {
        rows.iter().filter(|r| r.is_object()).cloned().collect()
    };
    match value {
        Value::Array(rows) => objects(rows),
        Value::Object(map) => {
            if let Some(Value::Array(rows)) = map.get("results") {
                return objects(rows);
            }
            if let Some(Value::Array(rows)) = map.get("json").and_then(|j| j.get("results")) {
                return objects(rows);
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

/// `normalizeGroupEvent`.
fn normalize_event(
    event: &Value,
    fallback_group_id: &str,
    following_ids: Option<&HashSet<String>>,
    following: Option<bool>,
) -> Value {
    let mut map: Map<String, Value> = event.as_object().cloned().unwrap_or_default();
    let id = event_id(event);
    let resolved = following.unwrap_or_else(|| {
        following_ids.is_some_and(|ids| ids.contains(&id)) || is_following(event)
    });
    let group_id = {
        let own = s(Some(event), "groupId");
        if own.is_empty() {
            fallback_group_id
        } else {
            own
        }
        .to_string()
    };
    let owner_id = {
        let own = s(Some(event), "ownerId");
        if own.is_empty() {
            group_id.clone()
        } else {
            own.to_string()
        }
    };
    let mut interest: Map<String, Value> = event
        .get("userInterest")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    interest.insert("isFollowing".into(), Value::Bool(resolved));
    map.insert("groupId".into(), Value::String(group_id));
    map.insert("ownerId".into(), Value::String(owner_id));
    map.insert("userInterest".into(), Value::Object(interest));
    map.insert(
        "title".into(),
        Value::String(replace_bio_symbols(s(Some(event), "title"))),
    );
    map.insert(
        "description".into(),
        Value::String(replace_bio_symbols(s(Some(event), "description"))),
    );
    Value::Object(map)
}

impl GroupDialog {
    /// `loadGroupEvents`: `getGroupCalendar`, then `normalizeGroupEvent` for
    /// each row.
    pub(super) fn load_events(&mut self, cx: &mut Context<Self>) {
        self.events.status = Status::Running;
        self.events.error.clear();
        self.events.request += 1;
        let request = self.events.request;
        let group_id = self.group_id.clone();
        self.run(
            cx,
            move |h| async move {
                let response = h
                    .vrchat_remote()
                    .group_calendar(group_id)
                    .await
                    .map_err(|e| e.to_string())?;
                response_json(&response, "VRChat tool request failed")
            },
            move |d, result, cx| {
                if d.events.request != request {
                    return;
                }
                match result {
                    Ok(json) => {
                        let fallback = d.group_id.clone();
                        d.events.rows = extract_rows(&json)
                            .iter()
                            .map(|e| normalize_event(e, &fallback, Some(&d.events.following), None))
                            .collect();
                        d.events.status = Status::Ready;
                    }
                    Err(message) => {
                        d.events.status = Status::Error;
                        d.events.error = user_facing_error(
                            &message,
                            &t("dialog.group.events.failed_to_load", cx),
                        );
                    }
                }
                cx.notify();
            },
        );
    }

    /// `loadFollowingGroupEvents`: `getFollowingGroupCalendars({ n: 100,
    /// offset: 0 })`; a failure changes nothing.
    pub(super) fn load_following_events(&mut self, cx: &mut Context<Self>) {
        self.events.following_request += 1;
        let request = self.events.following_request;
        self.run(
            cx,
            |h| async move {
                let response = h
                    .vrchat_remote()
                    .following_calendars(CalendarListParams {
                        n: Some(100),
                        offset: Some(0),
                        ..Default::default()
                    })
                    .await
                    .map_err(|e| e.to_string())?;
                response_json(&response, "VRChat tool request failed")
            },
            move |d, result, cx| {
                if d.events.following_request != request {
                    return;
                }
                let Ok(json) = result else {
                    return;
                };
                // `followingEventIds`.
                let ids: HashSet<String> = extract_rows(&json)
                    .iter()
                    .map(event_id)
                    .filter(|id| !id.is_empty())
                    .collect();
                let fallback = d.group_id.clone();
                d.events.rows = d
                    .events
                    .rows
                    .iter()
                    .map(|e| normalize_event(e, &fallback, Some(&ids), None))
                    .collect();
                d.events.following = ids;
                cx.notify();
            },
        );
    }

    /// `toggleGroupEventFollow`: `followGroupEvent`, then the row takes the
    /// response and the new follow state.
    fn toggle_event_follow(&mut self, event: Value, cx: &mut Context<Self>) {
        let id = event_id(&event);
        let group_id = {
            let own = event_group_id(&event);
            if own.is_empty() {
                self.group_id.clone()
            } else {
                own
            }
        };
        if id.is_empty() || group_id.is_empty() {
            return;
        }
        let next = !is_following(&event);
        let (call_group, call_event) = (group_id.clone(), id.clone());
        self.run(
            cx,
            move |h| async move {
                let response = h
                    .vrchat_remote()
                    .follow_group_event(call_group, call_event, next)
                    .await
                    .map_err(|e| e.to_string())?;
                response_json(&response, "VRChat tool request failed")
            },
            move |d, result, cx| match result {
                Ok(response) => {
                    if next {
                        d.events.following.insert(id.clone());
                    } else {
                        d.events.following.remove(&id);
                    }
                    for row in d.events.rows.iter_mut() {
                        if event_id(row) != id {
                            continue;
                        }
                        let mut merged: Map<String, Value> =
                            row.as_object().cloned().unwrap_or_default();
                        if let Some(update) = response.as_object() {
                            for (k, v) in update {
                                merged.insert(k.clone(), v.clone());
                            }
                        }
                        let mut interest: Map<String, Value> = row
                            .get("userInterest")
                            .and_then(Value::as_object)
                            .cloned()
                            .unwrap_or_default();
                        if let Some(update) =
                            response.get("userInterest").and_then(Value::as_object)
                        {
                            for (k, v) in update {
                                interest.insert(k.clone(), v.clone());
                            }
                        }
                        interest.insert("isFollowing".into(), Value::Bool(next));
                        merged.insert("userInterest".into(), Value::Object(interest));
                        *row = normalize_event(&Value::Object(merged), &group_id, None, Some(next));
                    }
                    cx.notify();
                }
                Err(message) => toast(
                    ToastKind::Error,
                    user_facing_error(
                        &message,
                        &t(
                            "host.tools_dialogs.toast.failed_to_update_group_event_follow_state",
                            cx,
                        ),
                    ),
                    cx,
                ),
            },
        );
    }

    /// `getCalendarIcs`, then `then` with the content (or an error toast).
    fn with_event_ics(
        &mut self,
        event: &Value,
        cx: &mut Context<Self>,
        then: impl FnOnce(String, &mut App) + 'static,
    ) {
        let group_id = event_group_id(event);
        let id = event_id(event);
        if group_id.is_empty() || id.is_empty() {
            return;
        }
        self.run(
            cx,
            move |h| async move {
                let response = h
                    .vrchat_remote()
                    .group_calendar_ics(group_id, id)
                    .await
                    .map_err(|e| e.to_string())?;
                if (200..300).contains(&response.status) {
                    Ok(response.data)
                } else {
                    Err("VRChat tool request failed".to_string())
                }
            },
            move |_, result, cx| match result {
                Ok(content) => {
                    let content = content.trim_start_matches('\u{feff}').trim_start().to_string();
                    if content.starts_with("BEGIN:VCALENDAR") {
                        then(content, cx);
                    } else {
                        toast(
                            ToastKind::Error,
                            t(
                                "dialog.tools.error.failed_to_download_ics_file_invalid_icalendar_content",
                                cx,
                            ),
                            cx,
                        );
                    }
                }
                Err(message) => toast(
                    ToastKind::Error,
                    user_facing_error(
                        &message,
                        &t("host.tools_dialogs.toast.failed_to_download_ics_file", cx),
                    ),
                    cx,
                ),
            },
        );
    }
}

// ------------------------------------------------------------ Event format

/// `eventTimeMs`-like: the instant in ms, if valid.
fn time_ms(value: &str) -> Option<i64> {
    if value.is_empty() {
        return None;
    }
    parse_date(value).map(|ts| ts.as_millisecond())
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// `eventTimeMs`: 0 when invalid.
fn event_time_ms(value: &str) -> i64 {
    time_ms(value).unwrap_or(0)
}

/// `eventEndTimeMs`.
fn event_end_ms(event: &Value) -> i64 {
    let end = s(Some(event), "endsAt");
    event_time_ms(if end.is_empty() {
        s(Some(event), "startsAt")
    } else {
        end
    })
}

/// `splitGroupEvents`: events that have not ended (by start) and those that
/// have (latest end first).
fn split_events(rows: &[Value], now: i64) -> (Vec<Value>, Vec<Value>) {
    let (mut upcoming, mut past): (Vec<Value>, Vec<Value>) = rows
        .iter()
        .cloned()
        .partition(|event| event_end_ms(event) >= now);
    upcoming.sort_by_key(|e| event_time_ms(s(Some(e), "startsAt")));
    past.sort_by_key(|e| std::cmp::Reverse(event_end_ms(e)));
    (upcoming, past)
}

/// `buildEventSeries`: events with the same group and title (any case), in
/// order of first appearance.
fn build_series(events: &[Value]) -> Vec<Vec<Value>> {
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
        .filter_map(|key| series.remove(&key))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum EventStatus {
    Live,
    Upcoming,
    Ended,
}

/// `eventStatus`.
fn event_status(event: &Value, now: i64) -> Option<EventStatus> {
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
fn is_cancelled(event: &Value) -> bool {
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

/// `defaultOccurrenceIndex`.
fn default_occurrence(events: &[Value], now: i64) -> usize {
    events
        .iter()
        .position(|e| event_status(e, now) != Some(EventStatus::Ended))
        .unwrap_or(events.len().saturating_sub(1))
}

/// `weeklySlotStart`: the first start, when every start shares weekday,
/// hour and minute.
fn weekly_slot_start(events: &[Value]) -> Option<String> {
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

/// `formatEventRange`.
fn format_range(event: &Value, with_date: bool, prefs: &DatePrefs) -> String {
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
fn event_image(event: &Value, group: Option<&Value>, resolution: u32, endpoint: &str) -> String {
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
fn path_segment(value: &str) -> String {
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
fn humanize(value: &str) -> String {
    let text = value.trim().replace('_', " ");
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// `GroupEventStatusLabel`.
fn status_label(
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

// ------------------------------------------------------------ View

pub(super) fn events_tab(
    d: &mut GroupDialog,
    this: &Entity<GroupDialog>,
    window: &mut Window,
    cx: &mut Context<GroupDialog>,
) -> AnyElement {
    // `loadEventsForTarget` and `loadFollowingEventsForActiveTab`, lazily:
    // the first time the tab is drawn.
    if d.events.status == Status::Idle {
        d.load_events(cx);
        d.load_following_events(cx);
    }

    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let now = now_ms();
    let rows = d.events.rows.clone();
    let loading = d.events.status == Status::Running;
    let can_manage = d.view(cx).can_manage_calendar;
    let (upcoming, past) = split_events(&rows, now);

    // The toolbar.
    let refresh_this = this.clone();
    let mut actions = toolbar_actions();
    if can_manage {
        actions = actions.child(toolbar_icon_button(
            "group-dialog-events-create",
            "calendar-plus",
            t("dialog.group.actions.create_event", cx),
            false,
            false,
            false,
            {
                let group = this.clone();
                move |_, window, cx| super::event_editor::open_create(&group, window, cx)
            },
        ));
    }
    actions = actions.child(toolbar_refresh_button(
        "group-dialog-events-refresh",
        loading,
        false,
        move |_, cx| {
            refresh_this.update(cx, |d, cx| {
                d.load_events(cx);
                d.load_following_events(cx);
            })
        },
        cx,
    ));
    let toolbar = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .child(
            toolbar_status(
                t_with(
                    "dialog.group_calendar.events_count_short",
                    &[("count", rows.len().to_string())],
                    cx,
                ),
                cx,
            )
            .mr_auto()
            .font_features(text_features(&["tnum"])),
        )
        .child(actions);

    let dashed = |child: AnyElement| {
        div()
            .rounded(radius_md())
            .border_1()
            .border_dashed()
            .border_color(p.get("border"))
            .p(px(12.))
            .text_size(px(14.))
            .text_color(muted)
            .child(child)
    };

    let mut body: Vec<AnyElement> = Vec::new();
    if !d.events.error.is_empty() {
        body.push(
            dashed(div().child(d.events.error.clone()).into_any_element()).into_any_element(),
        );
    }
    if rows.is_empty() && !loading && d.events.error.is_empty() {
        body.push(empty_events(&t("dialog.group.events.no_events", cx)));
    }
    if loading && rows.is_empty() {
        body.push(
            dashed(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(spinner_sized("group-dialog-events-loading", 16., muted))
                    .child(t("dialog.group.loading.loading", cx))
                    .into_any_element(),
            )
            .into_any_element(),
        );
    }
    if !rows.is_empty() {
        let upcoming_series = build_series(&upcoming);
        let past_series: Vec<Vec<Value>> = past.iter().map(|e| vec![e.clone()]).collect();
        body.push(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap(px(16.))
                .child(events_section(
                    d,
                    this,
                    "upcoming",
                    t("dialog.group.info.upcoming_events", cx),
                    upcoming_series,
                    t("dialog.group.events.no_upcoming_events", cx),
                    can_manage,
                    now,
                    window,
                    cx,
                ))
                .child(events_section(
                    d,
                    this,
                    "past",
                    t("dialog.group.info.past_events", cx),
                    past_series,
                    t("dialog.group.events.no_past_events", cx),
                    can_manage,
                    now,
                    window,
                    cx,
                ))
                .into_any_element(),
        );
    }

    entity_dialog_tab_content("group-dialog-events", window, cx)
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(toolbar)
        .children(body)
        .into_any_element()
}

/// `GroupEventsEmpty`.
fn empty_events(title: &str) -> AnyElement {
    Empty::new(title.to_string())
        .icon("calendar")
        .bordered()
        .min_h(px(128.))
        .into_any_element()
}

/// `GroupEventsSection`: a title and a two-column grid of series.
#[allow(clippy::too_many_arguments)]
fn events_section(
    d: &GroupDialog,
    this: &Entity<GroupDialog>,
    section: &'static str,
    title: SharedString,
    series: Vec<Vec<Value>>,
    empty_title: SharedString,
    can_manage: bool,
    now: i64,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let columns = if at_least(MD, window) { 2 } else { 1 };
    let cards: Vec<AnyElement> = series
        .iter()
        .enumerate()
        .map(|(index, events)| {
            let key = format!("{section}:{}:{index}", event_id(&events[0]));
            event_row(d, this, key, events, can_manage, false, now, cx)
        })
        .collect();
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap(px(8.))
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        )
        .child(if cards.is_empty() {
            empty_events(&empty_title)
        } else {
            div()
                .grid()
                .grid_cols(columns)
                .gap(px(8.))
                .children(cards.into_iter().map(|card| div().min_w_0().child(card)))
                .into_any_element()
        })
        .into_any_element()
}

/// `GroupEventRow` (`variant="series"`, `surface="card"`; with `plain` the
/// Overview summary's `surface="plain"` row, whose click opens the Events
/// tab).
#[allow(clippy::too_many_arguments)]
fn event_row(
    d: &GroupDialog,
    this: &Entity<GroupDialog>,
    key: String,
    events: &[Value],
    can_manage: bool,
    plain: bool,
    now: i64,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let askme = p.get("status-askme");
    let prefs = date_prefs(d.session.read(cx));
    let endpoint = d.session.read(cx).endpoint.clone();
    let group = d.group.clone();
    let group_name = s(group.as_ref(), "name").to_string();

    let selected_index = d
        .events
        .selected
        .get(&key)
        .copied()
        .unwrap_or_else(|| default_occurrence(events, now))
        .min(events.len() - 1);
    let event = events[selected_index].clone();
    // `followingIds.has(getEventId(event))`: the rows carry the state.
    let following = is_following(&event);
    let is_series = events.len() > 1;
    let cancelled = is_cancelled(&event);
    let title = {
        let own = s(Some(&event), "title").trim();
        if own.is_empty() {
            t("dialog.group_calendar.event_card.untitled_event", cx).to_string()
        } else {
            own.to_string()
        }
    };
    let time_label = match weekly_slot_start(events) {
        Some(first) if is_series => {
            let weekday = format_date_time(
                first.as_str(),
                &DateOptions::new().weekday(TextStyle::Long),
                &prefs,
                None,
                "",
            );
            t_with(
                "dialog.group_calendar.series.weekly",
                &[
                    ("weekday", weekday),
                    ("time", format_range(&event, false, &prefs)),
                ],
                cx,
            )
            .to_string()
        }
        _ => format_range(&event, true, &prefs),
    };

    // The thumbnail: `aspect-video w-24`.
    let thumbnail_url = event_image(&event, group.as_ref(), 256, &endpoint);
    let thumbnail = div()
        .flex_none()
        .w(px(96.))
        .h(px(54.))
        .overflow_hidden()
        .rounded(radius_md())
        .bg(p.get("muted"))
        .when(cancelled, |el| el.opacity(0.5))
        .child(
            RemoteImage::new(thumbnail_url)
                .size_hint(96.)
                .rounded(6.)
                .fallback(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon("image", 16., muted)),
                ),
        );

    let title_row = div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(4.))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .when(cancelled, |el| el.text_color(muted).line_through())
                .child(title.clone()),
        )
        .when(following, |el| el.child(icon("star", 12., askme)));
    let time_row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(6.))
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(muted)
        .font_features(text_features(&["tnum"]))
        .child(time_label)
        .when(!cancelled, |el| {
            el.children(status_label(&event, now, false, &prefs, cx))
        });
    let group_name_id = key.clone();
    let summary = div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(12.))
        .child(thumbnail)
        .child(
            div()
                .id(SharedString::from(format!(
                    "group-dialog-event-{group_name_id}"
                )))
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .group_hover(SharedString::from(format!("group-event-{key}")), |s| {
                    s.pr(px(56.))
                })
                .child(title_row)
                .child(time_row),
        );

    // The occurrence chips of a series.
    let chips = is_series.then(|| {
        let expanded = d.events.chips_expanded.contains(&key);
        let visible = if expanded {
            events.len()
        } else {
            COLLAPSED_CHIP_COUNT
                .max(selected_index + 1)
                .min(events.len())
        };
        let chip_options = DateOptions::new()
            .month(MonthStyle::TwoDigit)
            .day(Numeric::TwoDigit)
            .weekday(TextStyle::Short);
        let mut chips: Vec<AnyElement> = events
            .iter()
            .take(visible)
            .enumerate()
            .map(|(i, occurrence)| {
                let selected = i == selected_index;
                let ended = event_status(occurrence, now) == Some(EventStatus::Ended);
                let (this, row_key) = (this.clone(), key.clone());
                div()
                    .id(SharedString::from(format!(
                        "group-dialog-event-chip-{key}-{i}"
                    )))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .rounded(radius_md())
                    .px(px(6.))
                    .py(px(2.))
                    .text_size(px(12.))
                    .font_features(text_features(&["tnum"]))
                    .cursor_pointer()
                    .when(selected, |el| {
                        el.bg(p.get("muted")).text_color(p.get("foreground"))
                    })
                    .when(!selected, |el| {
                        el.text_color(muted)
                            .hover(|s| s.text_color(p.get("foreground")))
                            .when(ended, |el| el.opacity(0.5))
                    })
                    .when(is_following(occurrence), |el| {
                        el.child(icon("star", 12., askme))
                    })
                    .child(format_date_time(
                        s(Some(occurrence), "startsAt"),
                        &chip_options,
                        &prefs,
                        None,
                        "",
                    ))
                    .on_click(move |_, _, cx| {
                        let row_key = row_key.clone();
                        this.update(cx, |d, cx| {
                            d.events.selected.insert(row_key, i);
                            cx.notify();
                        })
                    })
                    .into_any_element()
            })
            .collect();
        if visible < events.len() {
            let (this, row_key) = (this.clone(), key.clone());
            chips.push(
                div()
                    .id(SharedString::from(format!(
                        "group-dialog-event-chips-more-{key}"
                    )))
                    .rounded(radius_md())
                    .px(px(6.))
                    .py(px(2.))
                    .text_size(px(12.))
                    .font_features(text_features(&["tnum"]))
                    .text_color(muted)
                    .cursor_pointer()
                    .hover(|s| s.text_color(p.get("foreground")))
                    .child(format!("+{}", events.len() - visible))
                    .on_click(move |_, _, cx| {
                        let row_key = row_key.clone();
                        this.update(cx, |d, cx| {
                            d.events.chips_expanded.insert(row_key);
                            cx.notify();
                        })
                    })
                    .into_any_element(),
            );
        }
        div().flex().flex_wrap().gap(px(2.)).children(chips)
    });

    // The follow and more buttons, shown on hover.
    let follow_label = if following {
        t("dialog.tools.label.unfollow_event", cx)
    } else {
        t("dialog.tools.label.follow_event", cx)
    };
    let follow = {
        let (this, event) = (this.clone(), event.clone());
        hint_tooltip(
            SharedString::from(format!("group-dialog-event-follow-tip-{key}")),
            Button::new(
                SharedString::from(format!("group-dialog-event-follow-{key}")),
                "",
            )
            .variant(ButtonVariant::Secondary)
            .size(ButtonSize::IconXsMd)
            .icon("star")
            .when(following, |b| b.text_color(askme))
            .on_click(move |_, _, cx| {
                let event = event.clone();
                this.update(cx, |d, cx| d.toggle_event_follow(event, cx))
            }),
            follow_label,
        )
    };
    let menu = {
        let more = Button::new(
            SharedString::from(format!("group-dialog-event-more-{key}")),
            "",
        )
        .variant(ButtonVariant::Secondary)
        .size(ButtonSize::IconXsMd)
        .icon("ellipsis");
        let link_event = event.clone();
        let (open_this, open_event) = (this.clone(), event.clone());
        let (save_this, save_event) = (this.clone(), event.clone());
        let (edit_this, edit_event) = (this.clone(), event.clone());
        let (delete_this, delete_event) = (this.clone(), event.clone());
        let mut menu = DropdownMenu::new(
            SharedString::from(format!("group-dialog-event-menu-{key}")),
            more,
        )
        .align(Align::End)
        .width(192.)
        .entry(
            MenuItem::new(t("dialog.tools.action.copy_event_link", cx))
                .icon("share-2")
                .on_select(move |_, cx| copy_event_link(&link_event, cx)),
        )
        .entry(
            MenuItem::new(t("dialog.group_calendar.event_card.export_to_calendar", cx))
                .icon("calendar")
                .on_select(move |_, cx| {
                    let event = open_event.clone();
                    open_this.update(cx, |d, cx| {
                        d.with_event_ics(&event, cx, |content, cx| {
                            // `openCalendarFile`.
                            if let Err(error) =
                                vrcx_0_host_desktop::calendar::open_calendar_file(&content)
                            {
                                toast(ToastKind::Error, error.to_string(), cx);
                            }
                        })
                    })
                }),
        )
        .entry(
            MenuItem::new(t("dialog.group_calendar.event_card.download_ics", cx))
                .icon("download")
                .on_select(move |_, cx| {
                    let event = save_event.clone();
                    let file_name = format!(
                        "{}.ics",
                        Some(event_id(&event))
                            .filter(|id| !id.is_empty())
                            .unwrap_or_else(|| "group-event".to_string())
                    );
                    save_this.update(cx, |d, cx| {
                        d.with_event_ics(&event, cx, move |content, cx| {
                            save_calendar_file(file_name, content, cx)
                        })
                    })
                }),
        );
        if can_manage {
            menu = menu
                .separator()
                .entry(
                    MenuItem::new(t("dialog.group_event_edit.edit_header", cx))
                        .icon("pencil")
                        .on_select(move |window, cx| {
                            super::event_editor::open_edit(&edit_this, &edit_event, window, cx)
                        }),
                )
                .entry(
                    MenuItem::new(t("common.actions.delete", cx))
                        .icon("trash-2")
                        .destructive()
                        .on_select(move |window, cx| {
                            super::event_editor::delete_event(
                                &delete_this,
                                event_id(&delete_event),
                                s(Some(&delete_event), "title").to_string(),
                                None,
                                window,
                                cx,
                            )
                        }),
                );
        }
        hint_tooltip(
            SharedString::from(format!("group-dialog-event-more-tip-{key}")),
            menu,
            t("accessibility.more", cx),
        )
    };
    let group_key = SharedString::from(format!("group-event-{key}"));
    let buttons = div()
        .absolute()
        .top(px(8.))
        .right(px(8.))
        .flex()
        .items_center()
        .gap(px(2.))
        .opacity(0.)
        .group_hover(group_key.clone(), |s| s.opacity(1.))
        .child(follow)
        .child(menu);

    let card = div()
        .id(SharedString::from(format!("group-dialog-event-card-{key}")))
        .group(group_key)
        .relative()
        .flex()
        .flex_col()
        .min_w_0()
        .gap(px(8.))
        .rounded(radius_lg())
        .when(!plain, |el| {
            el.border_1()
                .border_color(p.get("border"))
                .bg(p.get("object-surface"))
        })
        .p(px(8.))
        .hover(|s| s.bg(p.get("object-surface-hover")))
        .when(plain, |el| {
            let open = this.clone();
            el.cursor_pointer()
                .on_click(move |_, _, cx| open.update(cx, |d, cx| d.set_tab("events", cx)))
        })
        .child(summary)
        .children(chips)
        .child(buttons);

    // `GroupEventHoverCard`.
    let card_event = event.clone();
    let card_group = group.clone();
    let card_name = group_name.clone();
    let card_prefs = prefs.clone();
    let card_endpoint = endpoint.clone();
    HoverCard::new(
        SharedString::from(format!("group-dialog-event-hover-{key}")),
        card,
    )
    .side(Side::Right)
    .align(Align::Start)
    .side_offset(8.)
    .delays(
        std::time::Duration::from_millis(500),
        std::time::Duration::from_millis(120),
    )
    .width(320.)
    .padding(0.)
    .content(move |_, cx| {
        hover_card_content(
            &card_event,
            card_group.as_ref(),
            &card_name,
            following,
            &card_prefs,
            &card_endpoint,
            cx,
        )
    })
    .into_any_element()
}

/// `GroupEventHoverCardContent`.
fn hover_card_content(
    event: &Value,
    group: Option<&Value>,
    group_name: &str,
    following: bool,
    prefs: &DatePrefs,
    endpoint: &str,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let askme = p.get("status-askme");
    let now = now_ms();
    let banner = event_image(event, group, 512, endpoint);
    let icon_url = image_url(s(group, "iconUrl"), 64, endpoint);
    let title = {
        let own = s(Some(event), "title").trim();
        if own.is_empty() {
            t("dialog.group_calendar.event_card.untitled_event", cx).to_string()
        } else {
            own.to_string()
        }
    };
    let description = s(Some(event), "description").trim().to_string();
    let access = match s(Some(event), "accessType") {
        "public" => t("group_event_hover_card.access.public", cx).to_string(),
        "group" => t("group_event_hover_card.access.group", cx).to_string(),
        other => humanize(other),
    };
    let category = match s(Some(event), "category") {
        "other" => String::new(),
        other => humanize(other),
    };
    let meta = [access, category]
        .into_iter()
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{b7} ");
    let interested = event
        .get("interestedUserCount")
        .and_then(Value::as_i64)
        .unwrap_or(0);

    div()
        .flex()
        .flex_col()
        .child(
            div()
                .w_full()
                .h(px(180.))
                .overflow_hidden()
                .bg(p.get("muted"))
                .child(
                    RemoteImage::new(banner).size_hint(320.).fallback(
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("image", 24., muted)),
                    ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .p(px(12.))
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(6.))
                        .when(!icon_url.is_empty(), |el| {
                            el.child(
                                div()
                                    .flex_none()
                                    .size(px(16.))
                                    .overflow_hidden()
                                    .rounded(px(4.))
                                    .child(
                                        RemoteImage::new(icon_url.clone())
                                            .size_hint(16.)
                                            .rounded(4.),
                                    ),
                            )
                        })
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(muted)
                                .child(group_name.to_string()),
                        ),
                )
                .child(
                    div()
                        .line_clamp(2)
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.get("foreground"))
                        .child(title),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(px(6.))
                        .text_size(px(12.))
                        .text_color(muted)
                        .font_features(text_features(&["tnum"]))
                        .child(format_range(event, true, prefs))
                        .children(status_label(event, now, false, prefs, cx)),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(px(12.))
                        .gap_y(px(4.))
                        .text_size(px(12.))
                        .text_color(muted)
                        .when(!meta.is_empty(), |el| el.child(meta.clone()))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .font_features(text_features(&["tnum"]))
                                .child(icon("users", 12., muted))
                                .child(t_with(
                                    "group_event_hover_card.interested",
                                    &[("count", interested.to_string())],
                                    cx,
                                )),
                        )
                        .when(following, |el| {
                            el.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .text_color(askme)
                                    .child(icon("star", 12., askme))
                                    .child(t("group_event_hover_card.following", cx)),
                            )
                        }),
                )
                .when(!description.is_empty(), |el| {
                    el.child(
                        div()
                            .mt(px(4.))
                            .line_clamp(4)
                            .text_size(px(12.))
                            .line_height(px(12. * 1.625))
                            .text_color(muted)
                            .child(description.clone()),
                    )
                }),
        )
        .into_any_element()
}

// ------------------------------------------------------------ Actions

/// `copyEventLink`: `vrchatGroupCalendarUrl(groupId, eventId)`.
fn copy_event_link(event: &Value, cx: &mut App) {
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
fn save_calendar_file(file_name: String, content: String, cx: &mut App) {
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

/// `GroupEventSummary`'s data: whether the Overview shows the recent events
/// section (events, an error or a running load), after starting the load
/// (`loadEventsForTarget`) the first time.
pub(super) fn start_summary(d: &mut GroupDialog, cx: &mut Context<GroupDialog>) -> bool {
    if d.events.status == Status::Idle {
        d.load_events(cx);
        d.load_following_events(cx);
    }
    !d.events.rows.is_empty() || !d.events.error.is_empty() || d.events.status == Status::Running
}

/// `GroupEventSummary`: the first three of the upcoming then past events as
/// plain rows, or its loading, error and empty notes.
pub(super) fn events_summary(
    d: &GroupDialog,
    this: &Entity<GroupDialog>,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let note = |content: AnyElement| {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .p(px(12.))
            .rounded(radius_md())
            .border_1()
            .border_dashed()
            .border_color(p.get("border"))
            .text_size(px(14.))
            .text_color(p.get("muted-foreground"))
            .child(content)
            .into_any_element()
    };
    let now = now_ms();
    let (upcoming, past) = split_events(&d.events.rows, now);
    let rows: Vec<Value> = upcoming.into_iter().chain(past).take(3).collect();
    if rows.is_empty() {
        if d.events.status == Status::Running {
            return note(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(spinner_sized(
                        "group-dialog-events-summary-loading",
                        16.,
                        p.get("foreground"),
                    ))
                    .child(t("dialog.group.loading.loading", cx))
                    .into_any_element(),
            );
        }
        if !d.events.error.is_empty() {
            return note(d.events.error.clone().into_any_element());
        }
        return note(t("dialog.group.overview.no_recent_events", cx).into_any_element());
    }
    let cards: Vec<AnyElement> = rows
        .iter()
        .enumerate()
        .map(|(index, event)| {
            let key = format!("summary:{}:{index}", event_id(event));
            event_row(
                d,
                this,
                key,
                std::slice::from_ref(event),
                false,
                true,
                now,
                cx,
            )
        })
        .collect();
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .mx(px(-8.))
        .children(cards)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn event(title: &str, start: &str, end: &str) -> Value {
        json!({ "id": format!("cal_{title}{start}"), "title": title,
                "startsAt": start, "endsAt": end, "ownerId": "grp_a" })
    }

    #[test]
    fn cancelled_titles() {
        assert!(is_cancelled(&event("Cancelled: movie", "", "")));
        assert!(is_cancelled(&event(" [canceled] x", "", "")));
        assert!(is_cancelled(&event("(CANCELED)", "", "")));
        assert!(!is_cancelled(&event("Cancellation party", "", "")));
        assert!(!is_cancelled(&event("Movie night", "", "")));
    }

    #[test]
    fn splits_by_end_and_sorts() {
        let now = parse_date("2026-01-10T12:00:00Z").unwrap().as_millisecond();
        let rows = vec![
            event("b", "2026-01-12T10:00:00Z", "2026-01-12T11:00:00Z"),
            event("old1", "2026-01-01T10:00:00Z", "2026-01-01T11:00:00Z"),
            event("a", "2026-01-11T10:00:00Z", "2026-01-11T11:00:00Z"),
            event("old2", "2026-01-05T10:00:00Z", "2026-01-05T11:00:00Z"),
        ];
        let (upcoming, past) = split_events(&rows, now);
        let titles = |v: &[Value]| {
            v.iter()
                .map(|e| s(Some(e), "title").to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(titles(&upcoming), ["a", "b"]);
        assert_eq!(titles(&past), ["old2", "old1"]);
    }

    #[test]
    fn series_group_by_title_in_order() {
        let rows = vec![
            event("Movie", "2026-01-11T10:00:00Z", ""),
            event("Other", "2026-01-11T11:00:00Z", ""),
            event("movie ", "2026-01-18T10:00:00Z", ""),
        ];
        let series = build_series(&rows);
        assert_eq!(series.len(), 2);
        assert_eq!(series[0].len(), 2);
    }

    #[test]
    fn status_and_default_occurrence() {
        let now = parse_date("2026-01-10T12:00:00Z").unwrap().as_millisecond();
        let rows = vec![
            event("m", "2026-01-03T10:00:00Z", "2026-01-03T11:00:00Z"),
            event("m", "2026-01-10T11:00:00Z", "2026-01-10T13:00:00Z"),
            event("m", "2026-01-17T10:00:00Z", "2026-01-17T11:00:00Z"),
        ];
        assert_eq!(event_status(&rows[0], now), Some(EventStatus::Ended));
        assert_eq!(event_status(&rows[1], now), Some(EventStatus::Live));
        assert_eq!(event_status(&rows[2], now), Some(EventStatus::Upcoming));
        assert_eq!(default_occurrence(&rows, now), 1);
        assert_eq!(default_occurrence(&rows[..1], now), 0);
    }

    #[test]
    fn normalises_follow_state_and_group() {
        let raw = json!({ "id": "cal_1", "title": "t", "userInterest": { "x": 1 } });
        let ids: HashSet<String> = ["cal_1".to_string()].into();
        let out = normalize_event(&raw, "grp_a", Some(&ids), None);
        assert_eq!(out["groupId"], "grp_a");
        assert_eq!(out["ownerId"], "grp_a");
        assert_eq!(out["userInterest"]["isFollowing"], true);
        assert_eq!(out["userInterest"]["x"], 1);
        let out = normalize_event(&raw, "grp_a", None, Some(false));
        assert_eq!(out["userInterest"]["isFollowing"], false);
    }

    #[test]
    fn extracts_rows_from_each_shape() {
        let rows = json!([{ "id": "a" }, 3]);
        assert_eq!(extract_rows(&rows).len(), 1);
        assert_eq!(
            extract_rows(&json!({ "results": [{ "id": "a" }] })).len(),
            1
        );
        assert_eq!(
            extract_rows(&json!({ "json": { "results": [{ "id": "a" }] } })).len(),
            1
        );
        assert!(extract_rows(&json!("x")).is_empty());
    }

    #[test]
    fn path_segments_are_encoded() {
        assert_eq!(path_segment("grp_a-b"), "grp_a-b");
        assert_eq!(path_segment("a b/c"), "a%20b%2Fc");
    }
}
