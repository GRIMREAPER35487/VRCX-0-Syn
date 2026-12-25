//! `GroupModerationBanImportDialog.tsx`: pastes user ids, starts the ban
//! import and follows its status until it finishes or is cancelled.
//!
//! The status follows the runtime's `groupBanImportStatus` events (the
//! session keeps the latest and bumps `group_ban_import_revision`); it is
//! also read when a run starts and again every [`FALLBACK`] in case an event
//! was missed.

use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, SharedString, Subscription,
    Window,
};
use gpui_component::input::TextareaState;
use serde_json::{json, Value};
use vrcx_0_native_kit::components::{icon, progress, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::{text_area, textarea_state};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::rows::extract_ban_user_ids;
use crate::dialogs::host;
use crate::session::Session;

const DIALOG: &str = "group-moderation-ban-import";
/// How long a run may be silent before its status is read again.
const FALLBACK: Duration = Duration::from_secs(5);

/// `isGroupBanImportActive`.
fn is_active(status: &Value) -> bool {
    matches!(
        status.get("status").and_then(Value::as_str),
        Some("running") | Some("cancelling") | Some("pending")
    )
}

/// The run id of a finished import into `group_id` that banned someone.
pub(super) fn finished_run<'a>(status: &'a Value, group_id: &str) -> Option<&'a str> {
    let banned = status.get("succeeded").and_then(Value::as_u64) > Some(0);
    if is_active(status)
        || !banned
        || status.get("groupId").and_then(Value::as_str) != Some(group_id)
    {
        return None;
    }
    status.get("runId").and_then(Value::as_str)
}

/// Tells the other screens whom a run into `group_id` banned.
pub(super) fn note_banned(status: &Value, group_id: &str) {
    crate::revisions::note_members(group_id, banned_ids(status));
}

fn banned_ids(status: &Value) -> impl Iterator<Item = &str> {
    status
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|item| item.get("state").and_then(Value::as_str) == Some("succeeded"))
        .filter_map(|item| item.get("userId").and_then(Value::as_str))
}

struct BanImportDialog {
    session: Entity<Session>,
    group_id: String,
    input: Entity<TextareaState>,
    importing: bool,
    run_id: Option<String>,
    applied_items: usize,
    progress: (u64, u64),
    errors: String,
    result: String,
    on_imported: std::rc::Rc<dyn Fn(&mut App)>,
    /// The session's `group_ban_import_revision` last handled.
    seen_revision: u64,
    _sub: Option<Subscription>,
}

/// Opens the dialog for `group_id`; `on_imported` runs after a run that
/// banned someone (a reload of the tabs).
pub fn open(
    session: &Entity<Session>,
    group_id: &str,
    on_imported: impl Fn(&mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let input = textarea_state(
        &t("dialog.group_member_moderation.import_bans_placeholder", cx),
        window,
        cx,
    );
    let dialog = cx.new(|cx| BanImportDialog {
        session: session.clone(),
        group_id: group_id.to_string(),
        input,
        importing: false,
        run_id: None,
        applied_items: 0,
        progress: (0, 0),
        errors: String::new(),
        result: String::new(),
        on_imported: std::rc::Rc::new(on_imported),
        seen_revision: session.read(cx).group_ban_import_revision,
        _sub: Some(cx.observe(session, |d: &mut BanImportDialog, _, cx| d.on_event(cx))),
    });
    // A run that is already going for this group is followed.
    dialog.update(cx, |d, cx| d.hydrate(cx));
    host::open(
        DIALOG,
        dialog,
        host::DialogSpec::popover(|viewport| crate::dialogs::chrome::width(640., viewport)),
        window,
        cx,
    );
}

impl BanImportDialog {
    fn status_value(status: &impl serde::Serialize) -> Value {
        serde_json::to_value(status).unwrap_or(Value::Null)
    }

    /// `getGroupBanImportStatus`: pick up a run that is active.
    fn hydrate(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let status = backend
                .call(|h| Self::status_value(&h.group_ban_import_status()))
                .await;
            let _ = this.update(cx, |d, cx| {
                let Some(status) = status else { return };
                let group = status.get("groupId").and_then(Value::as_str);
                if !is_active(&status) || group != Some(d.group_id.as_str()) {
                    return;
                }
                d.run_id = status
                    .get("runId")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                d.applied_items = 0;
                d.importing = true;
                d.errors.clear();
                d.result.clear();
                d.apply_status(&status, cx);
                d.poll(cx);
            });
        })
        .detach();
    }

    /// `handleGroupBanImportStatusEvent`: the latest event's status.
    fn on_event(&mut self, cx: &mut Context<Self>) {
        let (revision, payload) = {
            let s = self.session.read(cx);
            (
                s.group_ban_import_revision,
                s.ancillary.get("groupBanImportStatus").cloned(),
            )
        };
        if revision == self.seen_revision {
            return;
        }
        self.seen_revision = revision;
        if let (true, Some(status)) = (self.importing, payload) {
            self.apply_status(&status, cx);
        }
    }

    /// `applyStatus`.
    fn apply_status(&mut self, status: &Value, cx: &mut Context<Self>) {
        if status.get("runId").and_then(Value::as_str) != self.run_id.as_deref() {
            return;
        }
        let num = |key: &str| status.get(key).and_then(Value::as_u64).unwrap_or(0);
        let (processed, total) = (num("processed"), num("total"));
        let active = is_active(status);
        self.progress = (
            if active {
                (processed + 1).min(total)
            } else {
                processed
            },
            total,
        );
        let items = status
            .get("items")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        for item in items.iter().skip(self.applied_items) {
            if item.get("state").and_then(Value::as_str) == Some("failed") {
                self.errors.push_str(&format!(
                    "{}: {}\n",
                    item.get("userId")
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                    item.get("message")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                ));
            }
        }
        self.applied_items = items.len();
        if !active {
            self.run_id = None;
            self.importing = false;
            self.progress = (0, 0);
            let key = if status.get("status").and_then(Value::as_str) == Some("completed") {
                "dialog.group_member_moderation.import_bans_done"
            } else {
                "dialog.group_member_moderation.import_bans_cancelled"
            };
            self.result = t_with(
                key,
                &[
                    ("success", num("succeeded").to_string()),
                    ("total", total.to_string()),
                ],
                cx,
            )
            .to_string();
            if num("succeeded") > 0 {
                note_banned(status, &self.group_id);
                let on_imported = self.on_imported.clone();
                on_imported(cx);
            }
        }
        cx.notify();
    }

    /// Reads the run's status now and again while it stays silent, until it
    /// is no longer active (events normally deliver it in between).
    fn poll(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| loop {
            let status = backend
                .call(|h| Self::status_value(&h.group_ban_import_status()))
                .await;
            let keep_going = this
                .update(cx, |d, cx| {
                    if !d.importing {
                        return false;
                    }
                    if let Some(status) = status {
                        d.apply_status(&status, cx);
                    }
                    d.importing
                })
                .unwrap_or(false);
            if !keep_going {
                break;
            }
            cx.background_executor().timer(FALLBACK).await;
        })
        .detach();
    }

    /// `startImport`.
    fn start_import(&mut self, cx: &mut Context<Self>) {
        let ids = extract_ban_user_ids(&self.input.read(cx).value());
        if ids.is_empty() {
            self.errors = t(
                "dialog.group_member_moderation.import_bans_no_ids_found",
                cx,
            )
            .to_string();
            cx.notify();
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.errors.clear();
        self.result.clear();
        let group_id = self.group_id.clone();
        cx.spawn(async move |this, cx| {
            let started = backend
                .call(move |h| {
                    let input =
                        serde_json::from_value(json!({"groupId": group_id, "userIds": ids}))
                            .map_err(|e| e.to_string())?;
                    h.group_ban_import_start(input)
                        .map(|status| Self::status_value(&status))
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("The runtime stopped.".to_string()));
            let _ = this.update(cx, |d, cx| {
                match started {
                    Ok(status) => {
                        d.run_id = status
                            .get("runId")
                            .and_then(Value::as_str)
                            .map(str::to_string);
                        d.applied_items = 0;
                        d.importing = true;
                        let total = status.get("total").and_then(Value::as_u64).unwrap_or(0);
                        d.progress = (total.min(1), total);
                        d.poll(cx);
                    }
                    Err(message) => d.errors = message,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// `cancelGroupBanImport`.
    fn cancel_import(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.background_spawn(async move {
            let _ = backend.call(|h| h.group_ban_import_cancel()).await;
        })
        .detach();
    }
}

impl Render for BanImportDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let has_input = !self.input.read(cx).value().trim().is_empty();
        let (start_page, cancel_page, clear_page) =
            (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        let (current, total) = self.progress;
        let percent = if total > 0 {
            (current as f32 / total as f32).min(1.)
        } else {
            0.
        };
        let editor: AnyElement = div()
            .when(self.importing, |el| el.opacity(0.5))
            .child(text_area(&self.input, window, cx))
            .into_any_element();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(text::BASE))
                    .font_weight(FontWeight::MEDIUM)
                    .child(t("dialog.group_member_moderation.import_bans", cx)),
            )
            .child(div().text_size(px(text::XS)).text_color(muted).child(t(
                "dialog.group_member_moderation.import_bans_description",
                cx,
            )))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.get("border"))
                    .p(px(10.))
                    .text_size(px(text::SM))
                    .child(icon("triangle-alert", 16., p.get("destructive")))
                    .child(
                        div()
                            .flex_1()
                            .child(t("dialog.group_member_moderation.import_bans_warning", cx)),
                    ),
            )
            .child(editor)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        Button::new(
                            "gm-import-start",
                            t("dialog.group_member_moderation.import_bans_start", cx),
                        )
                        .size(ButtonSize::Sm)
                        .disabled(!has_input || self.importing)
                        .on_click(move |_, _, cx| {
                            let _ = start_page.update(cx, |d, cx| d.start_import(cx));
                        }),
                    )
                    .children(self.importing.then(|| {
                        Button::new("gm-import-cancel", t("common.actions.cancel", cx))
                            .variant(ButtonVariant::Destructive)
                            .size(ButtonSize::Sm)
                            .on_click(move |_, _, cx| {
                                let _ = cancel_page.update(cx, |d, cx| d.cancel_import(cx));
                            })
                    })),
            )
            .children(self.importing.then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(text::SM))
                            .child(t("dialog.group_member_moderation.progress", cx))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("{current} / {total}")),
                            ),
                    )
                    .child(progress(percent * 100., 560., cx))
            }))
            .children((!self.errors.is_empty()).then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div().flex().child(
                            Button::new(
                                "gm-import-clear",
                                t(
                                    "dialog.group_member_moderation.import_bans_clear_errors",
                                    cx,
                                ),
                            )
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Sm)
                            .on_click(move |_, _, cx| {
                                let _ = clear_page.update(cx, |d, cx| {
                                    d.errors.clear();
                                    cx.notify();
                                });
                            }),
                        ),
                    )
                    .child(
                        div()
                            .text_size(px(text::XS))
                            .child(SharedString::from(self.errors.clone())),
                    )
            }))
            .children((!self.result.is_empty()).then(|| {
                div()
                    .text_size(px(text::SM))
                    .child(SharedString::from(self.result.clone()))
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_finished_run_of_this_group_with_bans_counts() {
        let items = json!({ "items": [
            { "userId": "usr_a", "state": "succeeded" },
            { "userId": "usr_b", "state": "failed" },
        ] });
        assert_eq!(banned_ids(&items).collect::<Vec<_>>(), ["usr_a"]);
        let status = |state: &str, succeeded: u64| json!({"runId": "run_1", "groupId": "grp_1", "status": state, "succeeded": succeeded});
        assert_eq!(
            finished_run(&status("completed", 2), "grp_1"),
            Some("run_1")
        );
        assert_eq!(
            finished_run(&status("cancelled", 1), "grp_1"),
            Some("run_1")
        );
        assert_eq!(finished_run(&status("running", 2), "grp_1"), None);
        assert_eq!(finished_run(&status("completed", 0), "grp_1"), None);
        assert_eq!(finished_run(&status("completed", 2), "grp_2"), None);
    }
}
