//! `GroupEventRow` (`group-event/GroupEventRow.tsx`) with its
//! `GroupEventStatusLabel`, `GroupEventHoverCard(Content)` and
//! `groupEventActions.ts`, for the group calendar's day, list and
//! discover views.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, App, Entity, FontWeight, SharedString, Window};
use serde_json::Value;
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{
    format_date_time, format_relative_time, parse_date, DateOptions, DatePrefs, MinUnit,
    MonthStyle, Numeric, RelativeStyle, TextStyle,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::layout::user_facing_error;
use vrcx_0_native_kit::overlay::{hint_tooltip, Align, DropdownMenu, HoverCard, MenuItem, Side};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text_features, theme};

use super::model::{
    default_occurrence_index, event_group_id, event_id, event_image, event_status, event_title,
    format_event_range, humanize, is_cancelled, path_segment, s, time_ms, weekly_slot_start,
    EventStatus, EVENT_SOON_WINDOW_MS,
};
use super::GroupCalendarDialog;
use crate::entity::actions::{copy_text, toast};
use crate::entity::text::date_prefs;
use crate::entity::user::image_url;
use crate::session::Session;

/// `COLLAPSED_CHIP_COUNT`.
const COLLAPSED_CHIP_COUNT: usize = 7;

/// `GroupEventRow`'s `variant`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Variant {
    Day,
    Series,
}

pub(super) type OnOpen = Rc<dyn Fn(&mut Window, &mut App)>;

/// One row's inputs.
pub(super) struct RowProps<'a> {
    /// A key unique among the rows on screen.
    pub key: String,
    pub events: &'a [Value],
    pub group_name: String,
    pub group_profile: Option<Value>,
    pub variant: Variant,
    pub on_open: Option<OnOpen>,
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

/// The title, or the untitled label.
fn title_of(event: &Value, cx: &App) -> String {
    match event_title(event) {
        Some(title) => title.to_string(),
        None => t("dialog.group_calendar.event_card.untitled_event", cx).to_string(),
    }
}

/// `GroupEventRow` (`surface="card"`).
pub(super) fn event_row(
    d: &GroupCalendarDialog,
    this: &Entity<GroupCalendarDialog>,
    props: RowProps,
    now: i64,
    cx: &mut App,
) -> AnyElement {
    let RowProps {
        key,
        events,
        group_name,
        group_profile,
        variant,
        on_open,
    } = props;
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let askme = p.get("status-askme");
    let prefs = date_prefs(d.session.read(cx));
    let endpoint = d.session.read(cx).endpoint.clone();

    let selected_index = d
        .rows
        .selected
        .get(&key)
        .copied()
        .unwrap_or_else(|| default_occurrence_index(events, now))
        .min(events.len() - 1);
    let event = events[selected_index].clone();
    let following = d.following.contains(&event_id(&event));
    let is_series = events.len() > 1;
    let cancelled = is_cancelled(&event);
    let title = title_of(&event, cx);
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
                    ("time", format_event_range(&event, false, &prefs)),
                ],
                cx,
            )
            .to_string()
        }
        _ => format_event_range(&event, variant == Variant::Series, &prefs),
    };

    // The thumbnail: `aspect-video w-24`.
    let thumbnail_url = event_image(&event, group_profile.as_ref(), 256, &endpoint);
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
            el.children(status_label(
                &event,
                now,
                variant == Variant::Day,
                &prefs,
                cx,
            ))
        });
    let group_key = SharedString::from(format!("group-calendar-event-{key}"));
    let summary = div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(12.))
        .child(thumbnail)
        .child(
            div()
                .id(SharedString::from(format!(
                    "group-calendar-event-text-{key}"
                )))
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .group_hover(group_key.clone(), |s| s.pr(px(56.)))
                .when(variant == Variant::Day, |el| {
                    el.child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(muted)
                            .child(group_name.clone()),
                    )
                })
                .child(title_row)
                .child(time_row),
        );

    // The occurrence chips of a series.
    let chips = is_series.then(|| {
        let expanded = d.rows.chips_expanded.contains(&key);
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
                let occurrence_following = d.following.contains(&event_id(occurrence));
                let (this, row_key) = (this.clone(), key.clone());
                div()
                    .id(SharedString::from(format!(
                        "group-calendar-event-chip-{key}-{i}"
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
                    .when(occurrence_following, |el| {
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
                        cx.stop_propagation();
                        let row_key = row_key.clone();
                        this.update(cx, |d, cx| {
                            d.rows.selected.insert(row_key, i);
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
                        "group-calendar-event-chips-more-{key}"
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
                        cx.stop_propagation();
                        let row_key = row_key.clone();
                        this.update(cx, |d, cx| {
                            d.rows.chips_expanded.insert(row_key);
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
            SharedString::from(format!("group-calendar-event-follow-tip-{key}")),
            Button::new(
                SharedString::from(format!("group-calendar-event-follow-{key}")),
                "",
            )
            .variant(ButtonVariant::Secondary)
            .size(ButtonSize::IconXsMd)
            .icon("star")
            .when(following, |b| b.text_color(askme))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let event = event.clone();
                this.update(cx, |d, cx| d.toggle_follow(event, cx))
            }),
            follow_label,
        )
    };
    let menu = {
        let more = Button::new(
            SharedString::from(format!("group-calendar-event-more-{key}")),
            "",
        )
        .variant(ButtonVariant::Secondary)
        .size(ButtonSize::IconXsMd)
        .icon("ellipsis");
        let link_event = event.clone();
        let (open_session, open_event) = (d.session.clone(), event.clone());
        let (save_session, save_event) = (d.session.clone(), event.clone());
        let menu = DropdownMenu::new(
            SharedString::from(format!("group-calendar-event-menu-{key}")),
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
                    with_event_ics(&open_session, &open_event, cx, |content, cx| {
                        // `openCalendarFile`.
                        if let Err(error) =
                            vrcx_0_host_desktop::calendar::open_calendar_file(&content)
                        {
                            toast(ToastKind::Error, error.to_string(), cx);
                        }
                    })
                }),
        )
        .entry(
            MenuItem::new(t("dialog.group_calendar.event_card.download_ics", cx))
                .icon("download")
                .on_select(move |_, cx| {
                    let file_name = format!(
                        "{}.ics",
                        Some(event_id(&save_event))
                            .filter(|id| !id.is_empty())
                            .unwrap_or_else(|| "group-event".to_string())
                    );
                    with_event_ics(&save_session, &save_event, cx, move |content, cx| {
                        save_calendar_file(file_name, content, cx)
                    })
                }),
        );
        hint_tooltip(
            SharedString::from(format!("group-calendar-event-more-tip-{key}")),
            menu,
            t("accessibility.more", cx),
        )
    };
    let buttons = div()
        .id(SharedString::from(format!(
            "group-calendar-event-buttons-{key}"
        )))
        .absolute()
        .top(px(8.))
        .right(px(8.))
        .flex()
        .items_center()
        .gap(px(2.))
        .opacity(0.)
        .group_hover(group_key.clone(), |s| s.opacity(1.))
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(follow)
        .child(menu);

    let card = div()
        .id(SharedString::from(format!(
            "group-calendar-event-card-{key}"
        )))
        .group(group_key)
        .relative()
        .flex()
        .flex_col()
        .min_w_0()
        .gap(px(8.))
        .rounded(radius_lg())
        .border_1()
        .border_color(p.get("border"))
        .bg(p.get("object-surface"))
        .p(px(8.))
        .hover(|s| s.bg(p.get("object-surface-hover")))
        .when_some(on_open, |el, open| {
            el.cursor_pointer()
                .on_click(move |_, window, cx| open(window, cx))
        })
        .child(summary)
        .children(chips)
        .child(buttons);

    // `GroupEventHoverCard`.
    let card_event = event.clone();
    let card_name = group_name.clone();
    let card_prefs = prefs.clone();
    let card_endpoint = endpoint.clone();
    HoverCard::new(
        SharedString::from(format!("group-calendar-event-hover-{key}")),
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
            group_profile.as_ref(),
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
pub(super) fn hover_card_content(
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
    let now = super::model::now_ms();
    let banner = event_image(event, group, 512, endpoint);
    let icon_url = image_url(s(group, "iconUrl"), 64, endpoint);
    let title = title_of(event, cx);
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
                        .child(format_event_range(event, true, prefs))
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
pub(super) fn copy_event_link(event: &Value, cx: &mut App) {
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

/// `getCalendarIcs`, then `then` with the content (or an error toast).
pub(super) fn with_event_ics(
    session: &Entity<Session>,
    event: &Value,
    cx: &mut App,
    then: impl FnOnce(String, &mut App) + 'static,
) {
    let group_id = event_group_id(event);
    let id = event_id(event);
    if group_id.is_empty() || id.is_empty() {
        return;
    }
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    cx.spawn(async move |cx| {
        let result = backend
            .call_async(move |h| async move {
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
            })
            .await
            .unwrap_or_else(|| Err(String::new()));
        cx.update(|cx| match result {
            Ok(content) => {
                let content = content
                    .trim_start_matches('\u{feff}')
                    .trim_start()
                    .to_string();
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
        });
    })
    .detach();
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
