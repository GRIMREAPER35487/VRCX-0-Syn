//! `InstanceCalendarEventMarker` (`components/instances/
//! InstanceCalendarEventMarker.tsx`): the calendar icon an instance with a
//! linked group event shows, whose hover card loads the event
//! (`appVrchatToolsGroupCalendarEventGet`) and shows
//! `GroupEventHoverCardContent`.
// Wired by `entity/instance.rs`' calendar marker (see the hand-off notes).

use std::time::Duration;

use gpui::{div, prelude::*, AnyElement, App, ElementId, FontWeight, Hsla, SharedString, Window};
use serde_json::Value;
use vrcx_0_core::entity_profile::replace_bio_symbols;
use vrcx_0_native_kit::components::{icon, spinner};
use vrcx_0_native_kit::dates::DatePrefs;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::{Align, HoverCard, Side};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text_features, theme};

use super::format::{
    event_id, event_status, format_event_range, humanize, s, time_ms, EventStatus,
};
use crate::entity::json::first_text;
use crate::entity::text::date_prefs;
use crate::entity::user::image_url;
use crate::entity::AppSession;
use crate::revisions::{Seen, Topic};

/// `EVENT_SOON_WINDOW_MS`.
const EVENT_SOON_WINDOW_MS: i64 = 24 * 60 * 60 * 1000;

/// The marker's own state: the loaded event and whether a request runs.
struct MarkerState {
    event: Option<Value>,
    running: bool,
    /// The event whose load failed since the pointer last came: one attempt
    /// per opening.
    failed: String,
    /// Events were edited since the event was loaded.
    groups_seen: Seen,
}

impl Default for MarkerState {
    fn default() -> Self {
        Self {
            event: None,
            running: false,
            failed: String::new(),
            groups_seen: Seen::new(Topic::Groups),
        }
    }
}

impl MarkerState {
    /// Whether opening the card should ask for `event`.
    fn wants(&self, event: &str) -> bool {
        !self.running && self.failed != event
    }

    /// The pointer came to the trigger: a failed or outdated event loads
    /// again.
    fn entered(&mut self) {
        self.failed.clear();
        if self.groups_seen.changed() {
            self.event = None;
        }
    }
}

/// `InstanceCalendarEventMarker`.
#[derive(IntoElement)]
pub struct CalendarEventMarker {
    id: ElementId,
    group_id: String,
    group_name: String,
    event_id: String,
    can_load: bool,
    color: Option<Hsla>,
}

impl CalendarEventMarker {
    pub fn new(
        id: impl Into<ElementId>,
        group_id: impl Into<String>,
        group_name: impl Into<String>,
        event_id: impl Into<String>,
        can_load: bool,
    ) -> Self {
        Self {
            id: id.into(),
            group_id: group_id.into(),
            group_name: group_name.into(),
            event_id: event_id.into(),
            can_load,
            color: None,
        }
    }

    /// The icon's colour (the web's `currentColor`).
    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl RenderOnce for CalendarEventMarker {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let state = window.use_keyed_state((self.id.clone(), "calendar-event"), cx, |_, _| {
            MarkerState::default()
        });
        let wanted = self.event_id.clone();
        let loaded = state
            .read(cx)
            .event
            .as_ref()
            .is_some_and(|event| event_id(event) == wanted);
        let hover_state = state.clone();
        let trigger = div()
            .id((self.id.clone(), "calendar-event-trigger"))
            .flex()
            .items_center()
            .on_hover(move |hovered, _, cx| {
                if *hovered {
                    hover_state.update(cx, |s, _| s.entered());
                }
            })
            .child(icon(
                "calendar-days",
                14.,
                self.color.unwrap_or_else(|| p.get("muted-foreground")),
            ));
        let (group_id, group_name, can_load) = (self.group_id, self.group_name, self.can_load);
        HoverCard::new(self.id, trigger)
            .side(Side::Top)
            .align(Align::Start)
            .side_offset(8.)
            .delays(Duration::from_millis(300), Duration::from_millis(120))
            .width(if loaded { 320. } else { 140. })
            .padding(if loaded { 0. } else { 10. })
            .content(move |_, cx| {
                let (event, running, wants) = {
                    let st = state.read(cx);
                    (
                        st.event
                            .clone()
                            .filter(|event| event_id(event) == wanted)
                            .unwrap_or(Value::Null),
                        st.running,
                        st.wants(&wanted),
                    )
                };
                if event.is_null() {
                    if can_load && wants {
                        load(&state, group_id.clone(), wanted.clone(), cx);
                    }
                    return if running || (can_load && wants) {
                        div()
                            .flex()
                            .items_center()
                            .child(spinner("calendar-event-spinner", cx))
                            .into_any_element()
                    } else {
                        label(cx)
                    };
                }
                let following = event
                    .pointer("/userInterest/isFollowing")
                    .and_then(Value::as_bool)
                    == Some(true);
                card(&event, &group_name, following, cx)
            })
    }
}

fn prefs(cx: &App) -> DatePrefs {
    cx.try_global::<AppSession>()
        .map(|session| date_prefs(session.0.read(cx)))
        .unwrap_or_else(|| DatePrefs::new("en"))
}

/// The plain `calendar_event` label.
fn label(cx: &App) -> AnyElement {
    div()
        .text_size(px(12.))
        .child(t("component.instance_action_bar.calendar_event", cx))
        .into_any_element()
}

/// `loadEvent`: `appVrchatToolsGroupCalendarEventGet`, then
/// `normalizeGroupEvent` (the title and description's bio symbols).
fn load(state: &gpui::Entity<MarkerState>, group_id: String, event_id: String, cx: &mut App) {
    let Some(backend) = cx
        .try_global::<AppSession>()
        .and_then(|session| session.0.read(cx).backend.clone())
    else {
        return;
    };
    state.update(cx, |s, _| s.running = true);
    let state = state.clone();
    let wanted = event_id.clone();
    cx.spawn(async move |cx| {
        let result: Option<Value> = backend
            .call_async(move |h| async move {
                let response = h
                    .vrchat_remote()
                    .group_calendar_event(group_id, event_id)
                    .await
                    .ok()?;
                if !(200..300).contains(&response.status) {
                    return None;
                }
                serde_json::from_str::<Value>(&response.data)
                    .ok()
                    .filter(Value::is_object)
            })
            .await
            .flatten();
        cx.update(|cx| {
            state.update(cx, |s, _| {
                s.running = false;
                if let Some(mut event) = result {
                    if let Value::Object(map) = &mut event {
                        for key in ["title", "description"] {
                            let text = replace_bio_symbols(
                                map.get(key).and_then(Value::as_str).unwrap_or(""),
                            );
                            map.insert(key.to_string(), Value::String(text));
                        }
                    }
                    s.event = Some(event);
                } else {
                    s.failed = wanted;
                }
            });
            cx.refresh_windows();
        });
    })
    .detach();
}

/// `GroupEventStatusLabel`.
fn status_label(event: &Value, now: i64, cx: &App) -> Option<AnyElement> {
    let p = theme(cx).palette().clone();
    let prefs = prefs(cx);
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
            let relative = vrcx_0_native_kit::dates::parse_date(&chrono::Utc::now().to_rfc3339())
                .map(|at| {
                    vrcx_0_native_kit::dates::format_relative_time(
                        s(Some(event), "startsAt"),
                        at,
                        &prefs.locale(),
                        vrcx_0_native_kit::dates::RelativeStyle::Long,
                        vrcx_0_native_kit::dates::MinUnit::Second,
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

/// `GroupEventHoverCardContent` without a group profile (the marker passes
/// none): the banner, the group name, the title, the time range and status,
/// the access and category, the interested count, following, and the
/// description.
fn card(event: &Value, group_name: &str, following: bool, cx: &mut App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let askme = p.get("status-askme");
    let now = vrcx_0_native_kit::dates::now_ms();
    let endpoint = cx
        .try_global::<AppSession>()
        .map(|session| session.0.read(cx).endpoint.clone())
        .unwrap_or_default();
    let prefs = prefs(cx);
    let raw_banner = first_text([
        s(Some(event), "imageUrl"),
        s(Some(event), "thumbnailImageUrl"),
    ]);
    let banner = image_url(&raw_banner, 512, &endpoint);
    let title = match s(Some(event), "title") {
        "" => t("dialog.group_calendar.event_card.untitled_event", cx).to_string(),
        title => title.to_string(),
    };
    let description = s(Some(event), "description").to_string();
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
    let range = format_event_range(event, true, &prefs);
    let status = status_label(event, now, cx);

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
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(muted)
                        .child(SharedString::from(group_name.to_string())),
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
                        .child(range)
                        .children(status),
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
                        .when(!meta.is_empty(), |el| el.child(meta))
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
                            .child(description),
                    )
                }),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_event_is_asked_once_per_opening() {
        let mut state = MarkerState::default();
        assert!(state.wants("cal_a"));
        state.failed = "cal_a".into();
        assert!(!state.wants("cal_a"));
        assert!(state.wants("cal_b"));
        state.entered();
        assert!(state.wants("cal_a"));
    }
}
