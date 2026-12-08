//! `UserVrchatAccountDialog` (`user-dialog/components`): the "VRChat
//! account" dialog opened from your own actions menu. Two tabs: account
//! standing (`appVrchatCurrentUserAccountStandingGet`: status, days until
//! cleared, sanction count and the raw JSON) and the content filters
//! (five switches saved with `appVrchatCurrentUserUpdate`
//! `{ contentFilters }`, optimistic with a revert on failure).

use gpui::{div, prelude::*, App, Context, Entity, SharedString, Window};
use serde_json::{json, Value};
use vrcx_0_application::social::VrchatCurrentUserUpdateInput;
use vrcx_0_native_kit::code::CodeBlock;
use vrcx_0_native_kit::components::{spinner, Button, ButtonSize, ButtonVariant, Switch, Tabs};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::{Collapsible, ToastKind};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, text, theme};

use super::parts;
use crate::entity::actions::toast;
use crate::entity::AppSession;
use crate::session::Session;

const DIALOG_ID: &str = "user-vrchat-account";
const DIALOG_WIDTH: f32 = 512.;

/// `CONTENT_FILTER_OPTIONS`: value and label key.
const FILTERS: [(&str, &str); 5] = [
    ("content_gore", "gore"),
    ("content_horror", "horror"),
    ("content_violence", "violence"),
    ("content_sex", "sex"),
    ("content_adult", "adult"),
];

enum Standing {
    Loading,
    Error(String),
    Loaded(Value),
}

pub struct VrchatAccountDialog {
    session: Entity<Session>,
    tab: usize,
    standing: Standing,
    raw_open: bool,
    /// `localFilters`: the optimistic list; `None` reads the user's.
    local_filters: Option<Vec<String>>,
    pending: bool,
}

/// `knownContentFilters`.
fn known_filters(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .filter(|v| FILTERS.iter().any(|(f, _)| f == v))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// The list after switching `filter` to `enabled`.
fn toggled(previous: &[String], filter: &str, enabled: bool) -> Vec<String> {
    let mut next: Vec<String> = previous.iter().filter(|v| *v != filter).cloned().collect();
    if enabled {
        next.push(filter.to_string());
    }
    next
}

impl VrchatAccountDialog {
    fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        let backend = session.read(cx).backend.clone();
        cx.spawn(async move |this, cx| {
            let result = parts::call(backend, |h| async move {
                let response = h
                    .vrchat_remote()
                    .account_standing()
                    .await
                    .map_err(|e| e.to_string())?;
                parts::response_ok(response.status, &response.data)?;
                let json = serde_json::from_str::<Value>(&response.data).unwrap_or(Value::Null);
                Ok(if json.is_object() { json } else { json!({}) })
            })
            .await;
            let _ = this.update(cx, |d, cx| {
                d.standing = match result {
                    Ok(json) => Standing::Loaded(json),
                    Err(error) => Standing::Error(if error.trim().is_empty() {
                        t("dialog.user.account_standing.load_failed", cx).to_string()
                    } else {
                        error
                    }),
                };
                cx.notify();
            });
        })
        .detach();
        Self {
            session,
            tab: 0,
            standing: Standing::Loading,
            raw_open: false,
            local_filters: None,
            pending: false,
        }
    }

    fn filters(&self, cx: &App) -> Vec<String> {
        self.local_filters.clone().unwrap_or_else(|| {
            known_filters(self.session.read(cx).current_user.get("contentFilters"))
        })
    }

    /// `toggleFilter`.
    fn toggle(&mut self, filter: &'static str, enabled: bool, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let previous = self.filters(cx);
        let next = toggled(&previous, filter, enabled);
        self.local_filters = Some(next.clone());
        self.pending = true;
        cx.notify();
        let backend = self.session.read(cx).backend.clone();
        let params = json!({ "contentFilters": next });
        cx.spawn(async move |this, cx| {
            let result = parts::call(backend, move |h| async move {
                let input: VrchatCurrentUserUpdateInput =
                    serde_json::from_value(json!({ "params": params }))
                        .map_err(|e| e.to_string())?;
                let response = h
                    .current_user_mutations()
                    .update_user(input)
                    .await
                    .map_err(|e| e.to_string())?;
                parts::response_ok(response.status, &response.data)?;
                Ok(serde_json::from_str::<Value>(&response.data).unwrap_or(Value::Null))
            })
            .await;
            cx.update(|cx| {
                let _ = this.update(cx, |d, cx| {
                    d.pending = false;
                    match result {
                        Ok(profile) => {
                            let saved = match profile.get("contentFilters") {
                                Some(v) if v.is_array() => known_filters(Some(v)),
                                _ => next,
                            };
                            d.local_filters = Some(saved);
                            if let Some(v) = profile.get("contentFilters").filter(|v| v.is_array())
                            {
                                let v = v.clone();
                                d.session.update(cx, |s, cx| {
                                    if let Some(user) = s.current_user.as_object_mut() {
                                        user.insert("contentFilters".into(), v);
                                    }
                                    cx.notify();
                                });
                            }
                        }
                        Err(error) => {
                            d.local_filters = Some(previous);
                            let title: SharedString = if error.trim().is_empty() {
                                t(
                                    "dialog.user.vrchat_account.content_filters.update_failed",
                                    cx,
                                )
                            } else {
                                error.into()
                            };
                            toast(ToastKind::Error, title, cx);
                        }
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn standing_panel(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = theme(cx).palette().clone();
        match &self.standing {
            Standing::Loading => div()
                .flex()
                .justify_center()
                .py(px(24.))
                .child(spinner("vrchat-account-standing-spinner", cx))
                .into_any_element(),
            Standing::Error(message) => div()
                .text_size(px(text::SM))
                .text_color(p.get("destructive"))
                .child(SharedString::from(message.clone()))
                .into_any_element(),
            Standing::Loaded(json) => {
                let standing = json.get("standing").and_then(Value::as_str).unwrap_or("");
                let days = json
                    .get("issueClearDays")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.);
                let sanctions = json
                    .get("sanctions")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                let good = standing == "good";
                let color: gpui::Hsla = gpui::rgb(if good { 0x10b981 } else { 0xf59e0b }).into();
                let muted = p.get("muted-foreground");
                let row = |label: SharedString, value: gpui::AnyElement| {
                    div()
                        .flex()
                        .gap(px(16.))
                        .child(div().text_color(muted).child(label))
                        .child(value)
                };
                let mut grid = div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .rounded(radius_lg())
                    .border_1()
                    .border_color(p.get("border"))
                    .px(px(12.))
                    .py(px(10.))
                    .text_size(px(text::SM))
                    .child(row(
                        t("dialog.user.account_standing.status", cx),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_color(color)
                            .child(vrcx_0_native_kit::components::icon(
                                if good { "shield-check" } else { "shield-alert" },
                                16.,
                                color,
                            ))
                            .child(SharedString::from(if standing.is_empty() {
                                "—".to_string()
                            } else {
                                let mut c = standing.chars();
                                c.next()
                                    .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                                    .unwrap_or_default()
                            }))
                            .into_any_element(),
                    ));
                if days > 0. {
                    grid = grid.child(row(
                        t("dialog.user.account_standing.issue_clear_days", cx),
                        div()
                            .child(SharedString::from(days.to_string()))
                            .into_any_element(),
                    ));
                }
                if sanctions > 0 {
                    grid = grid.child(row(
                        t("dialog.user.account_standing.sanctions", cx),
                        div()
                            .child(SharedString::from(sanctions.to_string()))
                            .into_any_element(),
                    ));
                }
                let this = cx.entity();
                let open = self.raw_open;
                let raw = serde_json::to_string_pretty(json).unwrap_or_default();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(grid)
                    .child(
                        Collapsible::new("vrchat-account-raw", open)
                            .trigger(
                                Button::new(
                                    "vrchat-account-raw-trigger",
                                    t("dialog.user.account_standing.raw_data", cx),
                                )
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::Sm)
                                .icon(if open {
                                    "chevron-down"
                                } else {
                                    "chevron-right"
                                })
                                .text_color(muted)
                                .on_click(move |_, _, cx| {
                                    this.update(cx, |d, cx| {
                                        d.raw_open = !d.raw_open;
                                        cx.notify();
                                    })
                                }),
                            )
                            .content(
                                div().pt(px(8.)).child(
                                    CodeBlock::new("vrchat-account-json", raw, "json")
                                        .small()
                                        .max_height(360.),
                                ),
                            ),
                    )
                    .into_any_element()
            }
        }
    }

    fn filters_panel(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let note = |key: &str, cx: &App| {
            div()
                .text_size(px(text::SM))
                .text_color(muted)
                .child(t(key, cx))
        };
        let hidden = self
            .session
            .read(cx)
            .current_user
            .get("hideContentFilterSettings")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if hidden {
            return note("dialog.user.vrchat_account.content_filters.unavailable", cx)
                .into_any_element();
        }
        let filters = self.filters(cx);
        let this = cx.entity();
        let pending = self.pending;
        let mut list = div()
            .flex()
            .flex_col()
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("border"));
        for (index, (value, key)) in FILTERS.iter().enumerate() {
            let toggle = this.clone();
            let value: &'static str = value;
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .px(px(12.))
                    .py(px(10.))
                    .when(index + 1 < FILTERS.len(), |el| {
                        el.border_b_1().border_color(p.get("border"))
                    })
                    .child(
                        div()
                            .min_w(px(0.))
                            .text_size(px(text::SM))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(t(
                                &format!("dialog.user.vrchat_account.content_filters.items.{key}"),
                                cx,
                            )),
                    )
                    .child(
                        Switch::new(
                            SharedString::from(format!("vrchat-content-filter-{key}")),
                            filters.iter().any(|f| f == value),
                        )
                        .disabled(pending)
                        .on_change(move |checked, _, cx| {
                            toggle.update(cx, |d, cx| d.toggle(value, checked, cx))
                        }),
                    ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(note(
                "dialog.user.vrchat_account.content_filters.description",
                cx,
            ))
            .child(list)
            .into_any_element()
    }
}

impl Render for VrchatAccountDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let body = if self.tab == 0 {
            self.standing_panel(cx)
        } else {
            self.filters_panel(cx)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(text::BASE))
                            .line_height(px(text::BASE))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(t("dialog.user.vrchat_account.header", cx)),
                    )
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .text_color(p.get("muted-foreground"))
                            .child(t("dialog.user.vrchat_account.description", cx)),
                    ),
            )
            .child(
                Tabs::new(
                    "vrchat-account-tabs",
                    [
                        t("dialog.user.vrchat_account.tabs.account_standing", cx),
                        t("dialog.user.vrchat_account.tabs.content_filters", cx),
                    ],
                )
                .selected(self.tab)
                .on_select(move |index, _, cx| {
                    this.update(cx, |d, cx| {
                        d.tab = index;
                        cx.notify();
                    })
                }),
            )
            .child(body)
    }
}

/// `UserVrchatAccountDialog` opened from the actions menu.
pub fn open(window: &mut Window, cx: &mut App) {
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    let state = cx.new(|cx| VrchatAccountDialog::new(session, cx));
    crate::dialogs::host::open(
        DIALOG_ID,
        state,
        crate::dialogs::host::DialogSpec::popover(|viewport| {
            DIALOG_WIDTH.min(f32::from(viewport.width) - 32.)
        }),
        window,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggling_adds_once_and_removes() {
        let on = toggled(&["content_sex".into()], "content_gore", true);
        assert_eq!(on, vec!["content_sex", "content_gore"]);
        assert_eq!(toggled(&on, "content_gore", true), on);
        assert_eq!(toggled(&on, "content_sex", false), vec!["content_gore"]);
    }

    #[test]
    fn unknown_filters_are_dropped() {
        let v = json!(["content_gore", "bogus", 3]);
        assert_eq!(known_filters(Some(&v)), vec!["content_gore"]);
        assert!(known_filters(None).is_empty());
    }
}
