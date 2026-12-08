//! `InstanceCalendarLinkDialog` (`components/instances/
//! InstanceCalendarLinkDialog.tsx`) with `setCalendarLink` of
//! `useInstanceActionBarController`: pick one of the group's calendar events
//! near now and assign it to the instance (`appVrchatInstanceCalendarLinkSet`),
//! or remove the link. [`marker`] is `InstanceCalendarEventMarker`, the
//! linked event's hover card.

pub mod format;
pub mod marker;

use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, FontWeight, SharedString, Window};
use serde_json::Value;
use vrcx_0_core::entity_profile::replace_bio_symbols;
use vrcx_0_native_kit::components::{spinner, Button, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::user_facing_error;
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css_size, px};
use vrcx_0_native_kit::theme::{text, theme};

use self::format::{event_id, format_event_range, linkable_calendar_events, s};
use super::host::{self, DialogSpec};
use super::settings_integration_ui::footer;
use crate::entity::actions::toast;
use crate::entity::text::date_prefs;
use crate::entity::AppSession;
use crate::session::Session;

const ID: &str = "instance-calendar-link-dialog";

/// Runs with the instance record the link request answered with
/// (`setInstanceInfo(resolveInstanceSource(response.json))`).
pub type OnLinked = Rc<dyn Fn(&Value, &mut App)>;

/// `sm:max-w-md`.
fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    448f32.min(f32::from(viewport.width) - 32.)
}

/// The `calendar_link` hook: `(location, group id, current event id)`.
pub fn open(args: (String, String, String), window: &mut Window, cx: &mut App) {
    open_with(args, None, window, cx);
}

/// [`open`], calling `on_linked` with the updated instance record after a
/// successful assign or remove.
pub fn open_with(
    (location, group_id, current): (String, String, String),
    on_linked: Option<OnLinked>,
    window: &mut Window,
    cx: &mut App,
) {
    if group_id.is_empty() {
        return;
    }
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    let dialog = cx.new(|cx| {
        let mut dialog = CalendarLinkDialog {
            session,
            location,
            group_id,
            selected: current.clone(),
            current,
            events: Vec::new(),
            loading: false,
            error: String::new(),
            busy: false,
            request: 0,
            on_linked,
        };
        dialog.load(cx);
        dialog
    });
    let footer_dialog = dialog.clone();
    host::open(
        ID,
        dialog,
        DialogSpec::popover(dialog_width).footer(move |_, cx| footer_view(&footer_dialog, cx)),
        window,
        cx,
    );
}

struct CalendarLinkDialog {
    session: Entity<Session>,
    location: String,
    group_id: String,
    /// `currentEventId`.
    current: String,
    /// `selectedEventId`.
    selected: String,
    /// The linkable events.
    events: Vec<Value>,
    loading: bool,
    error: String,
    /// `busy === 'calendar-link'`.
    busy: bool,
    request: u64,
    on_linked: Option<OnLinked>,
}

/// `unwrapVrchatResponse`: the body of a 2xx answer, else the API's error
/// message (empty when it has none).
fn response_json(
    response: Result<vrcx_0_contracts::vrchat_api::VrchatResponse, impl std::fmt::Display>,
) -> Result<Value, String> {
    let response = response.map_err(|e| e.to_string())?;
    let json = serde_json::from_str::<Value>(&response.data).ok();
    let api_error = json
        .as_ref()
        .and_then(|j| j.get("error"))
        .filter(|e| e.is_object() || e.as_str().is_some_and(|s| !s.trim().is_empty()));
    if (200..300).contains(&response.status) && api_error.is_none() {
        return Ok(json.unwrap_or(Value::Null));
    }
    Err(api_error
        .and_then(|e| {
            e.as_str()
                .map(str::to_string)
                .or_else(|| e.get("message").and_then(Value::as_str).map(str::to_string))
        })
        .unwrap_or_default())
}

/// `extractGroupEventRows`.
fn event_rows(value: &Value) -> Vec<Value> {
    let rows = match value {
        Value::Array(rows) => Some(rows),
        Value::Object(map) => map
            .get("results")
            .or_else(|| map.get("json").and_then(|j| j.get("results")))
            .and_then(Value::as_array),
        _ => None,
    };
    rows.map(|rows| rows.iter().filter(|r| r.is_object()).cloned().collect())
        .unwrap_or_default()
}

/// `normalizeGroupEvent`'s title and description: bio symbols replaced.
fn normalized(event: &Value) -> Value {
    let mut event = event.clone();
    if let Value::Object(map) = &mut event {
        for key in ["title", "description"] {
            let text = replace_bio_symbols(map.get(key).and_then(Value::as_str).unwrap_or(""));
            map.insert(key.to_string(), Value::String(text));
        }
    }
    event
}

impl CalendarLinkDialog {
    /// The effect: `getGroupCalendar({ groupId }, { force: true })`.
    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.request += 1;
        let request = self.request;
        self.loading = true;
        self.error.clear();
        self.events.clear();
        self.selected = self.current.clone();
        let group_id = self.group_id.clone();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    response_json(h.vrchat_remote().group_calendar(group_id).await)
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |d, cx| {
                if d.request != request {
                    return;
                }
                d.loading = false;
                match result {
                    Ok(json) => {
                        let rows: Vec<Value> = event_rows(&json).iter().map(normalized).collect();
                        d.events = linkable_calendar_events(&rows, now_ms());
                        if d.current.is_empty() {
                            if let Some(first) = d.events.first() {
                                d.selected = event_id(first);
                            }
                        }
                    }
                    Err(message) => {
                        d.error = user_facing_error(
                            &message,
                            &t("dialog.group.events.failed_to_load", cx),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `setCalendarLink`, then `submit`'s close on success.
    fn submit(&mut self, event: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.location.is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.busy = true;
        cx.notify();
        let location = self.location.clone();
        let linking = event.is_some();
        let window_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    response_json(
                        h.vrchat_remote()
                            .instance_calendar_link(location, event)
                            .await,
                    )
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let closed = this
                .update(cx, |d, cx| {
                    d.busy = false;
                    cx.notify();
                    match result {
                        Ok(json) => {
                            if let Some(on_linked) = d.on_linked.clone() {
                                if json.is_object() {
                                    on_linked(&json, cx);
                                }
                            }
                            let key = if linking {
                                "component.instance_action_bar.calendar_link.linked"
                            } else {
                                "component.instance_action_bar.calendar_link.unlinked"
                            };
                            toast(ToastKind::Success, t(key, cx), cx);
                            true
                        }
                        Err(message) => {
                            let title = if message.trim().is_empty() {
                                t("component.instance_action_bar.calendar_link.failed", cx)
                            } else {
                                SharedString::from(message)
                            };
                            toast(ToastKind::Error, title, cx);
                            false
                        }
                    }
                })
                .unwrap_or(false);
            if closed {
                cx.update(|cx| {
                    let _ = window_handle.update(cx, |_, window, cx| host::close(ID, window, cx));
                });
            }
        })
        .detach();
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

impl Render for CalendarLinkDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let muted = |label: SharedString| {
            div()
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .text_color(p.get("muted-foreground"))
                .child(label)
        };
        let body: AnyElement = if self.loading {
            div()
                .min_h(px(64.))
                .flex()
                .items_center()
                .justify_center()
                .child(spinner("calendar-link-spinner", cx))
                .into_any_element()
        } else if !self.error.is_empty() {
            muted(self.error.clone().into()).into_any_element()
        } else if !self.events.is_empty() {
            let prefs = date_prefs(self.session.read(cx));
            let labels: Vec<SharedString> = self
                .events
                .iter()
                .map(|event| {
                    let title = s(Some(event), "title");
                    let name = if title.is_empty() {
                        event_id(event)
                    } else {
                        title.to_string()
                    };
                    format!("{name} ({})", format_event_range(event, true, &prefs)).into()
                })
                .collect();
            let ids: Vec<String> = self.events.iter().map(event_id).collect();
            let selected = ids
                .iter()
                .position(|id| *id == self.selected)
                .unwrap_or(ids.len());
            // `w-full` of the dialog's body.
            let width = dialog_width(css_size(window.viewport_size())) - 32.;
            div()
                .w_full()
                .child(
                    Select::new("calendar-link-event", labels, selected, width)
                        .placeholder(t("component.instance_action_bar.calendar_link.event", cx))
                        .on_change(move |index, _, cx| {
                            if let Some(id) = ids.get(index).cloned() {
                                this.update(cx, |d, cx| {
                                    d.selected = id;
                                    cx.notify();
                                });
                            }
                        }),
                )
                .into_any_element()
        } else {
            muted(t(
                "component.instance_action_bar.calendar_link.no_events",
                cx,
            ))
            .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .text_size(px(text::BASE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("component.instance_action_bar.calendar_link.header", cx)),
            )
            .child(body)
    }
}

/// `DialogFooter`: remove (left), cancel, assign.
fn footer_view(dialog: &Entity<CalendarLinkDialog>, cx: &App) -> AnyElement {
    let d = dialog.read(cx);
    let (busy, loading) = (d.busy, d.loading);
    let has_current = !d.current.is_empty();
    let can_assign = !(busy || loading || d.selected.is_empty() || d.selected == d.current);
    let selected = d.selected.clone();
    let mut buttons: Vec<AnyElement> = Vec::new();
    if has_current {
        let remove = dialog.clone();
        buttons.push(
            Button::new(
                "calendar-link-remove",
                t("component.instance_action_bar.calendar_link.remove", cx),
            )
            .variant(ButtonVariant::Destructive)
            .disabled(busy)
            .on_click(move |_, window, cx| {
                remove.update(cx, |d, cx| d.submit(None, window, cx));
            })
            .into_any_element(),
        );
        buttons.push(div().flex_1().into_any_element());
    }
    buttons.push(
        Button::new("calendar-link-cancel", t("common.actions.cancel", cx))
            .variant(ButtonVariant::Outline)
            .disabled(busy)
            .on_click(|_, window, cx| host::close(ID, window, cx))
            .into_any_element(),
    );
    let assign = dialog.clone();
    buttons.push(
        Button::new(
            "calendar-link-assign",
            t("component.instance_action_bar.calendar_link.assign", cx),
        )
        .disabled(!can_assign)
        .on_click(move |_, window, cx| {
            let selected = selected.clone();
            assign.update(cx, |d, cx| d.submit(Some(selected), window, cx));
        })
        .into_any_element(),
    );
    footer(buttons, cx)
}
