//! `GroupCalendarDiscoverView`: the live or upcoming events of every group
//! (`appVrchatToolsCalendarDiscoverGet`), by start time or by follows, in a
//! two-column grid with "load more".

use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, Context, Entity, Window};
use serde_json::Value;
use vrcx_0_contracts::vrchat_requests::{
    CalendarDiscoverParams, CalendarDiscoverScope, CalendarDiscoverSort,
};
use vrcx_0_native_kit::components::{Button, ButtonVariant, ToggleGroup, ToggleGroupVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::user_facing_error;
use vrcx_0_native_kit::page::{at_least, MD};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;

use super::event_row::{event_row, OnOpen, RowProps, Variant};
use super::model::{event_group_id, event_id, is_followed_by_user, now_ms, s};
use super::{
    empty_events, normalize_event, response_error, scroll_area, switch_field, GroupCalendarDialog,
};
use crate::entity::actions::{self, toast};

/// `DISCOVER_PAGE_SIZE`.
const DISCOVER_PAGE_SIZE: i32 = 30;

#[derive(Default)]
/// The view's state (`scope`, `sort`, `linkedInstanceOnly`, `events`,
/// `nextCursor`, `loading`, `requestRef`).
pub(super) struct Discover {
    live: bool,
    /// `follows_descending` rather than `startTime_ascending`.
    by_follows: bool,
    linked_only: bool,
    pub(super) events: Vec<Value>,
    next_cursor: String,
    loading: bool,
    request: u64,
}

/// `ownerGroupProfile`.
fn owner_group_profile(event: &Value, group_id: &str) -> Value {
    serde_json::json!({
        "id": group_id,
        "name": s(Some(event), "ownerName"),
        "iconUrl": s(Some(event), "ownerIconUrl"),
    })
}

/// `{ results, nextCursor }` of a discover page: the normalised rows and
/// the cursor.
fn parse_page(data: &str) -> (Vec<Value>, String) {
    let json = serde_json::from_str::<Value>(data).unwrap_or(Value::Null);
    let rows = json
        .get("results")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter(|r| r.is_object())
                .map(normalize_event)
                .collect()
        })
        .unwrap_or_default();
    let cursor = json
        .get("nextCursor")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    (rows, cursor)
}

impl GroupCalendarDialog {
    /// `loadEvents(append)`.
    pub(super) fn load_discover(&mut self, append: bool, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let d = &mut self.discover;
        d.request += 1;
        let request = d.request;
        d.loading = true;
        let params = CalendarDiscoverParams {
            scope: Some(if d.live {
                CalendarDiscoverScope::Live
            } else {
                CalendarDiscoverScope::Upcoming
            }),
            n: Some(DISCOVER_PAGE_SIZE),
            upcoming_sort: (!d.live).then_some(if d.by_follows {
                CalendarDiscoverSort::FollowsDescending
            } else {
                CalendarDiscoverSort::StartTimeAscending
            }),
            require_linked_instance: d.linked_only.then_some(true),
            next_cursor: append.then(|| d.next_cursor.clone()),
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let response = h
                        .vrchat_remote()
                        .discover_calendars(params)
                        .await
                        .map_err(|e| e.to_string())?;
                    match response_error(
                        response.status,
                        &response.data,
                        "VRChat tool request failed",
                    ) {
                        Some(e) => Err(e),
                        None => Ok(parse_page(&response.data)),
                    }
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |dialog, cx| {
                if dialog.discover.request != request {
                    return;
                }
                dialog.discover.loading = false;
                match result {
                    Ok((rows, cursor)) => {
                        // `onFollowedEvents`.
                        for row in rows.iter().filter(|r| is_followed_by_user(r)) {
                            dialog.following.insert(event_id(row));
                        }
                        if append {
                            dialog.discover.events.extend(rows);
                        } else {
                            dialog.discover.events = rows;
                        }
                        dialog.discover.next_cursor = cursor;
                    }
                    Err(message) => {
                        let fallback =
                            t("host.tools_dialogs.toast.failed_to_load_group_events", cx);
                        toast(ToastKind::Error, user_facing_error(&message, &fallback), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// The discover view.
pub(super) fn view(
    d: &mut GroupCalendarDialog,
    this: &Entity<GroupCalendarDialog>,
    window: &mut Window,
    cx: &mut Context<GroupCalendarDialog>,
) -> AnyElement {
    let now = now_ms();
    let loading = d.discover.loading;
    let scope_this = this.clone();
    let mut toolbar = div().flex().flex_wrap().items_center().gap(px(12.)).child(
        ToggleGroup::new(
            "group-calendar-discover-scope",
            [
                t("dialog.group_calendar.discover.live", cx),
                t("dialog.group_calendar.discover.upcoming", cx),
            ],
        )
        .variant(ToggleGroupVariant::Outline)
        .separators()
        .selected(Some(usize::from(!d.discover.live)))
        .on_select(move |ix, _, cx| {
            scope_this.update(cx, |dialog, cx| {
                let live = ix == 0;
                if dialog.discover.live != live {
                    dialog.discover.live = live;
                    dialog.load_discover(false, cx);
                }
            });
        }),
    );
    if !d.discover.live {
        let sort_this = this.clone();
        toolbar = toolbar.child(
            ToggleGroup::new(
                "group-calendar-discover-sort",
                [
                    t("dialog.group_calendar.discover.sort_start_time", cx),
                    t("dialog.group_calendar.discover.sort_follows", cx),
                ],
            )
            .variant(ToggleGroupVariant::Outline)
            .separators()
            .selected(Some(usize::from(d.discover.by_follows)))
            .on_select(move |ix, _, cx| {
                sort_this.update(cx, |dialog, cx| {
                    let by_follows = ix == 1;
                    if dialog.discover.by_follows != by_follows {
                        dialog.discover.by_follows = by_follows;
                        dialog.load_discover(false, cx);
                    }
                });
            }),
        );
    }
    let linked_this = this.clone();
    let refresh_this = this.clone();
    toolbar = toolbar
        .child(switch_field(
            "group-calendar-discover-linked-instance",
            d.discover.linked_only,
            t("dialog.group_calendar.discover.linked_instance_only", cx),
            move |checked, _, cx| {
                linked_this.update(cx, |dialog, cx| {
                    dialog.discover.linked_only = checked;
                    dialog.load_discover(false, cx);
                });
            },
        ))
        .child(
            div().ml_auto().child(
                Button::new(
                    "group-calendar-discover-refresh",
                    t("common.actions.refresh", cx),
                )
                .variant(ButtonVariant::Outline)
                .icon("refresh-cw")
                .disabled(loading)
                .on_click(move |_, _, cx| {
                    refresh_this.update(cx, |dialog, cx| dialog.load_discover(false, cx));
                }),
            ),
        );

    let content: AnyElement = if d.discover.events.is_empty() {
        empty_events(if loading {
            t("dialog.group_calendar.loading_events", cx)
        } else {
            t("dialog.group_calendar.no_events", cx)
        })
    } else {
        let columns = if at_least(MD, window) { 2 } else { 1 };
        let cards: Vec<AnyElement> = d
            .discover
            .events
            .clone()
            .iter()
            .map(|event| {
                let group_id = event_group_id(event);
                let profile = d
                    .group_profiles
                    .get(&group_id)
                    .cloned()
                    .unwrap_or_else(|| owner_group_profile(event, &group_id));
                let name = d
                    .group_names
                    .get(&group_id)
                    .filter(|n| !n.is_empty())
                    .cloned()
                    .or_else(|| {
                        Some(s(Some(&profile), "name").to_string()).filter(|n| !n.is_empty())
                    })
                    .unwrap_or_else(|| group_id.clone());
                let open: Option<OnOpen> = (!group_id.is_empty()).then(|| {
                    let (id, title) = (group_id.clone(), name.clone());
                    Rc::new(move |window: &mut Window, cx: &mut gpui::App| {
                        actions::open_group((id.clone(), title.clone()), window, cx)
                    }) as OnOpen
                });
                div()
                    .min_w_0()
                    .child(event_row(
                        d,
                        this,
                        RowProps {
                            key: format!("discover:{}", event_id(event)),
                            events: std::slice::from_ref(event),
                            group_name: name,
                            group_profile: Some(profile),
                            variant: Variant::Series,
                            on_open: open,
                        },
                        now,
                        cx,
                    ))
                    .into_any_element()
            })
            .collect();
        let more_this = this.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .pr(px(12.))
            .child(div().grid().grid_cols(columns).gap(px(8.)).children(cards))
            .when(!d.discover.next_cursor.is_empty(), |el| {
                el.child(
                    div().flex().justify_center().child(
                        Button::new("group-calendar-discover-more", t("common.load_more", cx))
                            .variant(ButtonVariant::Outline)
                            .disabled(loading)
                            .on_click(move |_, _, cx| {
                                more_this.update(cx, |dialog, cx| dialog.load_discover(true, cx));
                            }),
                    ),
                )
            })
            .into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(toolbar)
        .child(scroll_area("group-calendar-discover", 0.55, window).child(content))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_keeps_object_rows_and_the_cursor() {
        let (rows, cursor) = parse_page(
            r#"{"results":[{"id":"evt_1","title":"Movie night"},5,{"id":"evt_2"}],"nextCursor":"c1"}"#,
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(cursor, "c1");
        let (rows, cursor) = parse_page(r#"{"results":[{"id":"evt_1"}],"nextCursor":3}"#);
        assert_eq!(rows.len(), 1);
        assert_eq!(cursor, "");
        assert!(parse_page("nope").0.is_empty());
    }

    #[test]
    fn the_owner_stands_in_for_a_missing_group_profile() {
        let event =
            serde_json::json!({"ownerName": "Group One", "ownerIconUrl": "https://x/i.png"});
        let profile = owner_group_profile(&event, "grp_1");
        assert_eq!(s(Some(&profile), "id"), "grp_1");
        assert_eq!(s(Some(&profile), "name"), "Group One");
        assert_eq!(s(Some(&profile), "iconUrl"), "https://x/i.png");
        assert_eq!(owner_group_profile(&serde_json::json!({}), "g")["name"], "");
    }

    #[test]
    fn followed_rows_are_the_ones_the_user_follows() {
        assert!(is_followed_by_user(
            &serde_json::json!({"userInterest": {"isFollowing": true}})
        ));
        assert!(!is_followed_by_user(
            &serde_json::json!({"userInterest": {}})
        ));
    }

    #[test]
    fn titles_and_descriptions_are_normalised() {
        let row = normalize_event(&serde_json::json!({"id": "e", "title": "A"}));
        assert_eq!(row["description"], "");
        assert_eq!(row["title"], "A");
    }
}
