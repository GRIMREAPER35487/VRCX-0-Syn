//! `OfflineRecordDialog` (`offline-record/`): the setup wizard while no
//! recorder is connected and its status panel after. This module holds the
//! dialog and its state; `wizard`, `login`, `status` and `webhook` draw the
//! parts, `service` talks to the recorder and `model` is the pure logic.
//!
//! The probe is the one every action returns (the `runThenRefreshStatus`
//! read) or the newest `feedLoggerHealth` event, a finished
//! `feedLoggerSync` reads the history again, and a sync's toasts come from
//! that event ([`on_sync_event`]), so automatic syncs show them too.
//! The device login QR code is shown as its verification URL: the kit has
//! no QR encoder.

mod login;
mod model;
mod service;
mod status;
mod webhook;
mod wizard;

pub(crate) use service::toast_action_failed;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{div, prelude::*, App, Context, Entity, FontWeight, SharedString, Subscription, Window};
use gpui_component::input::{InputEvent, InputState};
use serde_json::Value;
use vrcx_0_native_kit::forms::field_description;
use vrcx_0_native_kit::i18n::{current_locale, t, t_count};
use vrcx_0_native_kit::input::{input_state, secret_input_state};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::super::chrome::width_2xl;
use super::super::host;
use crate::entity::actions::{toast, EntityActions};
use crate::entity::modal::Confirm;
use crate::revisions::{self, Topic};
use crate::session::Session;
use model::{Probe, ProbeOrder};
pub(super) use service::confirm_disabling_backup_with_recorder;
use service::{Action, Outcome};

const DIALOG: &str = "tool-offline-record";
/// `DEVICE_LOGIN_STATUS_POLL_MS`.
const DEVICE_LOGIN_POLL_TICKS: u32 = 3;

/// `useOfflineRecordStore().riskAcknowledged`: kept for the whole run.
static RISK_ACKNOWLEDGED: AtomicBool = AtomicBool::new(false);

/// What a `feedLoggerSync` event tells the user.
#[derive(Debug, PartialEq)]
enum SyncNotice {
    Backfilled(i64),
    Skipped(i64),
    Failed(Option<String>),
}

fn sync_notices(event: &Value) -> Vec<SyncNotice> {
    let count = |key: &str| event.get(key).and_then(Value::as_i64).unwrap_or(0);
    match event.get("state").and_then(Value::as_str) {
        Some("finished") => [
            SyncNotice::Backfilled(count("inserted")),
            SyncNotice::Skipped(count("skipped")),
        ]
        .into_iter()
        .filter(|n| !matches!(n, SyncNotice::Backfilled(0) | SyncNotice::Skipped(0)))
        .collect(),
        Some("failed") => {
            let message = event.get("message").and_then(Value::as_str);
            vec![SyncNotice::Failed(message.map(str::to_string))]
        }
        _ => Vec::new(),
    }
}

/// `handleFeedLoggerSyncEvent`'s toasts, for the session to call on every
/// `feedLoggerSync` event.
pub(crate) fn on_sync_event(event: &Value, cx: &mut App) {
    for notice in sync_notices(event) {
        let (kind, key, count) = match &notice {
            SyncNotice::Backfilled(n) => (
                ToastKind::Success,
                "offline_record.toast.backfilled",
                Some(*n),
            ),
            SyncNotice::Skipped(n) => {
                (ToastKind::Warning, "offline_record.toast.skipped", Some(*n))
            }
            SyncNotice::Failed(_) => (
                ToastKind::Error,
                "offline_record.toast.backfill_failed",
                None,
            ),
        };
        let title = match count {
            Some(n) => t_count(key, n, &[("count", n.to_string())], cx),
            None => t(key, cx),
        };
        let detail = match notice {
            SyncNotice::Failed(message) => message,
            _ => None,
        };
        if let Some(toaster) = cx
            .try_global::<EntityActions>()
            .and_then(|a| a.toaster.clone())
        {
            toaster.update(cx, |toaster, cx| {
                toaster.add(kind, title, detail.as_deref(), cx);
            });
        }
    }
}

/// `FeedLoggerSettingsView`.
struct Settings {
    address: Option<String>,
    saved_credentials_available: bool,
}

/// What `refresh` reads before the status.
struct Loaded {
    settings: Settings,
    backup_ready: bool,
    history: Option<(u64, Vec<(i64, u32)>)>,
}

pub struct OfflineRecordDialog {
    session: Entity<Session>,
    settings: Option<Settings>,
    backup_ready: bool,
    busy: bool,
    connect_error: String,
    probe: Option<Probe>,
    /// Which status read is the newest one taken.
    probe_order: ProbeOrder,
    /// The `feedLoggerHealth` and `feedLoggerSync` values already applied.
    health_event: Value,
    sync_event: Value,
    history: Option<(u64, Vec<(i64, u32)>)>,
    // The setup wizard.
    address: Entity<InputState>,
    password: Entity<InputState>,
    entering_password: bool,
    // The VRChat login form.
    save_password: bool,
    qr_method: Option<bool>,
    username: Entity<InputState>,
    vrchat_password: Entity<InputState>,
    code: Entity<InputState>,
    two_factor_method: Option<String>,
    relogin: bool,
    // The webhook section.
    webhook_url: Entity<InputState>,
    webhook_text: Option<bool>,
    webhook_editing: bool,
    /// Bumped when the dialog closes, which stops its tasks.
    generation: u64,
    device_poll: bool,
    _subscriptions: Vec<Subscription>,
}

pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let address = input_state("http://192.168.1.10:8787", "", window, cx);
    let password = secret_input_state("", "", window, cx);
    let username = input_state("", "", window, cx);
    let vrchat_password = secret_input_state("", "", window, cx);
    let code = input_state(&t("offline_record.two_factor_code", cx), "", window, cx);
    let webhook_url = input_state("https://discord.com/api/webhooks/...", "", window, cx);
    let dialog = cx.new(|cx| {
        // Typed values drive the buttons' disabled states.
        let mut subscriptions: Vec<Subscription> = [
            &address,
            &password,
            &username,
            &vrchat_password,
            &code,
            &webhook_url,
        ]
        .into_iter()
        .map(|field| {
            cx.subscribe_in(
                field,
                window,
                |_: &mut OfflineRecordDialog, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                },
            )
        })
        .collect();
        subscriptions.push(cx.observe_in(
            session,
            window,
            |d: &mut OfflineRecordDialog, _, window, cx| d.apply_events(window, cx),
        ));
        let health_event = session.read(cx).ancillary["feedLoggerHealth"].clone();
        let sync_event = session.read(cx).ancillary["feedLoggerSync"].clone();
        OfflineRecordDialog {
            session: session.clone(),
            settings: None,
            backup_ready: false,
            busy: false,
            connect_error: String::new(),
            probe: None,
            probe_order: ProbeOrder::default(),
            health_event,
            sync_event,
            history: None,
            address: address.clone(),
            password: password.clone(),
            entering_password: false,
            save_password: true,
            qr_method: None,
            username: username.clone(),
            vrchat_password: vrchat_password.clone(),
            code: code.clone(),
            two_factor_method: None,
            relogin: false,
            webhook_url: webhook_url.clone(),
            webhook_text: None,
            webhook_editing: false,
            generation: 0,
            device_poll: false,
            _subscriptions: subscriptions,
        }
    });
    let closing = dialog.clone();
    let mut spec = host::DialogSpec::popover(width_2xl);
    spec.on_close = Some(Box::new(move |_, cx| {
        closing.update(cx, |d, _| d.generation += 1);
    }));
    host::open(DIALOG, dialog.clone(), spec, window, cx);
    dialog.update(cx, |d, cx| d.refresh(window, cx));
}

impl OfflineRecordDialog {
    fn status(&self) -> Option<&model::Status> {
        self.probe.as_ref().and_then(Probe::status)
    }

    fn risk_acknowledged() -> bool {
        RISK_ACKNOWLEDGED.load(Ordering::Relaxed)
    }

    fn current_user_id(&self, cx: &App) -> String {
        self.session.read(cx).user_id.to_string()
    }

    fn report_error(text: String, cx: &mut App) {
        toast(ToastKind::Error, text, cx);
    }

    fn report_action_failed(cx: &mut App) {
        let text = t("offline_record.action_failed", cx).to_string();
        Self::report_error(text, cx);
    }

    /// Whether a device login is waiting for the user to approve it.
    fn device_login_waiting(&self) -> bool {
        self.status()
            .is_some_and(|s| matches!(s.device_login, Some(model::DeviceLogin::Waiting { .. })))
    }

    fn set_probe(&mut self, value: Option<&Value>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(probe) = value.and_then(Probe::parse) {
            self.probe_order.supersede();
            self.probe = Some(probe);
        }
        self.sync_device_poll(window, cx);
    }

    /// The recorder's events: a new status, and a sync that finished (it
    /// added to the history).
    fn apply_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ancillary = &self.session.read(cx).ancillary;
        let health = &ancillary["feedLoggerHealth"];
        let health = (*health != self.health_event).then(|| health.clone());
        let sync = &ancillary["feedLoggerSync"];
        let sync = (*sync != self.sync_event).then(|| sync.clone());
        if let Some(health) = health {
            // A probe of an address that was since removed is dropped.
            if self.settings.as_ref().is_some_and(|s| s.address.is_some()) {
                self.set_probe(Some(&health), window, cx);
                cx.notify();
            }
            self.health_event = health;
        }
        if let Some(sync) = sync {
            if sync["state"] == "finished" {
                self.reload_history(cx);
            }
            self.sync_event = sync;
        }
    }

    /// `refresh`: the settings and the backup settings first, so the address
    /// and Disconnect show, then, with an address, the status.
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let generation = self.generation;
        cx.spawn_in(window, async move |this, cx| {
            let loaded = backend
                .call_async(|h| async move {
                    let view = h.feed_logger().settings_view().map_err(|e| e.to_string())?;
                    let backup = h.profile_backup().settings();
                    Ok::<_, String>(Loaded {
                        settings: Settings {
                            address: view.address,
                            saved_credentials_available: view.saved_credentials_available,
                        },
                        backup_ready: model::is_automatic_backup_ready(
                            backup.auto_enabled,
                            &backup.auto_target_dir,
                        ),
                        history: service::backfill_history(&h),
                    })
                })
                .await;
            let ticket = this.update(cx, |d, cx| {
                if d.generation != generation {
                    return None;
                }
                cx.notify();
                let Some(Ok(loaded)) = loaded else {
                    Self::report_action_failed(cx);
                    return None;
                };
                let has_address = loaded.settings.address.is_some();
                if !has_address {
                    d.probe_order.supersede();
                    d.probe = None;
                }
                d.backup_ready = loaded.backup_ready;
                d.history = loaded.history;
                d.settings = Some(loaded.settings);
                has_address.then(|| d.probe_order.start())
            });
            let Ok(Some(ticket)) = ticket else {
                return;
            };
            let probe = backend
                .call_async(|h| async move {
                    let probe = h.feed_logger().probe().await.ok()?;
                    serde_json::to_value(&probe).ok()
                })
                .await
                .flatten();
            let _ = this.update_in(cx, |d, window, cx| {
                if d.generation != generation || !d.probe_order.accept(ticket) {
                    return;
                }
                if let Some(probe) = probe.as_ref().and_then(Probe::parse) {
                    d.probe = Some(probe);
                }
                d.sync_device_poll(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The `run` of the dialog: `busy` while `action` runs, a toast on
    /// failure and `after` on success.
    fn run(
        &mut self,
        action: Action,
        after: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.busy = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = backend
                .call_async(move |h| service::perform(h, action))
                .await;
            let _ = this.update_in(cx, |d, window, cx| {
                d.busy = false;
                match result {
                    Some(Ok(outcome)) => {
                        d.apply_outcome(outcome, window, cx);
                        revisions::bump(Topic::ToolsStatus, cx);
                        after(d, window, cx);
                    }
                    Some(Err(error)) => {
                        let text = error.text(cx);
                        Self::report_error(text, cx);
                    }
                    None => Self::report_action_failed(cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The probe, and after a sync the account mismatch toast and the history
    /// ([`on_sync_event`] toasts the rest).
    fn apply_outcome(&mut self, outcome: Outcome, window: &mut Window, cx: &mut Context<Self>) {
        self.set_probe(outcome.probe.as_ref(), window, cx);
        let Some(report) = outcome.sync else {
            return;
        };
        match report.get("result").and_then(Value::as_str) {
            Some("accountMismatch") => {
                let title = t("offline_record.health.account_mismatch", cx).to_string();
                toast(ToastKind::Error, title, cx);
            }
            Some("synced") if report.get("inserted").and_then(Value::as_i64).unwrap_or(0) > 0 => {
                self.reload_history(cx);
            }
            _ => {}
        }
    }

    /// `backfillRevision`: reads the backfill history again.
    fn reload_history(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let history = backend.call(service::backfill_history).await.flatten();
            let _ = this.update(cx, |d, cx| {
                d.history = history;
                cx.notify();
            });
        })
        .detach();
    }

    /// While a device login waits, ticks every second (the countdown) and
    /// reads the status every three (`DEVICE_LOGIN_STATUS_POLL_MS`).
    fn sync_device_poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.device_login_waiting() || self.device_poll {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.device_poll = true;
        let generation = self.generation;
        cx.spawn_in(window, async move |this, cx| {
            let mut tick = 0u32;
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                tick += 1;
                let mut ticket = None;
                let probe = if tick.is_multiple_of(DEVICE_LOGIN_POLL_TICKS) {
                    ticket = this.update(cx, |d, _| d.probe_order.start()).ok();
                    backend
                        .call_async(|h| async move {
                            let probe = h.feed_logger().probe().await.ok()?;
                            serde_json::to_value(&probe).ok()
                        })
                        .await
                        .flatten()
                } else {
                    None
                };
                let Ok(keep) = this.update_in(cx, |d, _, cx| {
                    if d.generation != generation {
                        d.device_poll = false;
                        return false;
                    }
                    let newest = ticket.is_some_and(|ticket| d.probe_order.accept(ticket));
                    if let Some(probe) = probe.as_ref().filter(|_| newest).and_then(Probe::parse) {
                        d.probe = Some(probe);
                    }
                    let waiting = d.device_login_waiting();
                    if !waiting {
                        d.device_poll = false;
                        revisions::bump(Topic::ToolsStatus, cx);
                    }
                    cx.notify();
                    waiting
                }) else {
                    break;
                };
                if !keep {
                    break;
                }
            }
        })
        .detach();
    }

    /// `connect`.
    fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let address = self.address.read(cx).value().trim().to_string();
        let password = self.password.read(cx).value().to_string();
        self.connect_error.clear();
        let current_user_id = self.current_user_id(cx);
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.busy = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = backend
                .call_async(move |h| service::perform(h, Action::Connect { address, password }))
                .await;
            let _ = this.update_in(cx, |d, window, cx| {
                d.busy = false;
                match result {
                    Some(Ok(outcome)) => {
                        d.set_probe(outcome.probe.as_ref(), window, cx);
                        revisions::bump(Topic::ToolsStatus, cx);
                        let connected = matches!(d.probe, Some(Probe::Connected(_)));
                        if !connected {
                            let failure = model::resolve_health(d.probe.as_ref(), &current_user_id);
                            d.connect_error = match failure {
                                Some(f) => t(f.message_key, cx).to_string(),
                                None => t("offline_record.action_failed", cx).to_string(),
                            };
                        }
                        d.refresh(window, cx);
                    }
                    Some(Err(error)) => {
                        let text = error.text(cx);
                        Self::report_error(text, cx);
                        d.refresh(window, cx);
                    }
                    None => Self::report_action_failed(cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `disconnect`: confirms, syncs, signs the recorder out and forgets it.
    fn disconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let caught_up = self.status().is_some_and(|s| s.unsynced_frames == 0);
        let handle = window.window_handle();
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let options = cx.update(|cx| Confirm {
                details: String::new(),
                title: t("offline_record.disconnect_confirm_title", cx).to_string(),
                description: t("offline_record.disconnect_confirm_description", cx).to_string(),
                confirm_text: t("offline_record.disconnect", cx).to_string(),
                cancel_text: t("common.actions.cancel", cx).to_string(),
                destructive: true,
            });
            let removed = service::ask(cx, handle, options).await
                && service::sync_then_remove_recorder(&backend, caught_up, handle, cx).await;
            let _ = cx.update_window(handle, |_, window, cx| {
                this.update(cx, |d, cx| {
                    d.busy = false;
                    if removed {
                        revisions::bump(Topic::ToolsStatus, cx);
                        // Setup starts again on the address step.
                        d.entering_password = false;
                        d.connect_error.clear();
                        d.password.update(cx, |s, cx| s.set_value("", window, cx));
                        d.probe_order.supersede();
                        d.probe = None;
                        d.refresh(window, cx);
                    }
                    cx.notify();
                })
            });
        })
        .detach();
    }

    /// The sign out of the login section: confirms, syncs and signs out.
    fn sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let caught_up = self.status().is_some_and(|s| s.unsynced_frames == 0);
        let handle = window.window_handle();
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let options = cx.update(|cx| Confirm {
                details: String::new(),
                title: t("offline_record.sign_out_confirm_title", cx).to_string(),
                description: t("offline_record.sign_out_confirm_description", cx).to_string(),
                confirm_text: t("offline_record.sign_out", cx).to_string(),
                cancel_text: t("common.actions.cancel", cx).to_string(),
                destructive: true,
            });
            let go = service::ask(cx, handle, options).await
                && service::sync_recorder_before_leaving(&backend, caught_up, handle, cx).await;
            let _ = cx.update_window(handle, |_, window, cx| {
                this.update(cx, |d, cx| {
                    d.busy = false;
                    if go {
                        // `runThenRefreshStatus(run, unpair)`.
                        d.run(Action::SignOut, |_, _, _| {}, window, cx);
                    }
                    cx.notify();
                })
            });
        })
        .detach();
    }

    fn open_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        host::close(DIALOG, window, cx);
        super::profile_backup::open(&self.session, window, cx);
    }
}

/// `SectionTitle`.
fn section_title(text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .text_size(px(text::SM))
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}

impl Render for OfflineRecordDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let guide = {
            let url = model::guide_url(current_locale(cx));
            div()
                .id("offline-record-guide")
                .flex()
                .items_center()
                .gap(px(4.))
                .w_auto()
                .cursor_pointer()
                .text_size(px(text::XS))
                .text_color(p.get("muted-foreground"))
                .hover(|s| s.text_color(p.get("foreground")))
                .child(vrcx_0_native_kit::components::icon(
                    "book-open",
                    14.,
                    p.get("muted-foreground"),
                ))
                .child(t("offline_record.guide", cx))
                .on_click(move |_, _, cx| cx.open_url(&url))
        };
        let note = |key: &str, cx: &App| {
            div()
                .flex()
                .gap(px(6.))
                .text_size(px(text::XS))
                .line_height(px(text::XS * 1.625))
                .text_color(p.get("muted-foreground"))
                .child("\u{2022}")
                .child(div().flex_1().child(t(key, cx)))
        };
        let header = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pb(px(16.))
            .border_b_1()
            .border_color(p.get("border"))
            .child(
                div()
                    .text_size(px(text::BASE))
                    .font_weight(FontWeight::MEDIUM)
                    .child(t("offline_record.header", cx)),
            )
            .child(field_description(
                t("offline_record.dialog_description", cx),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(note("offline_record.scope_note", cx))
                    .child(note("offline_record.shutdown_note", cx)),
            )
            .child(guide);

        let setup_step = self.settings.as_ref().and_then(|s| {
            model::resolve_setup_step(true, s.address.is_some(), self.backup_ready, self.status())
        });
        let mut body = div().flex().flex_col().gap(px(20.)).pt(px(4.));
        if let (Some(_), Some(step)) = (self.settings.as_ref(), setup_step) {
            body = body.child(self.wizard(step, &this, cx));
        }
        if self.settings.as_ref().is_some_and(|s| s.address.is_some()) && setup_step.is_none() {
            body = body.child(self.status_panel(&this, cx));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header)
            .child(body)
    }
}

pub(super) fn acknowledge_risk(acknowledged: bool) {
    RISK_ACKNOWLEDGED.store(acknowledged, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sync_events_report_entries_skips_and_failures() {
        let finished = json!({ "state": "finished", "inserted": 2, "skipped": 0 });
        assert_eq!(sync_notices(&finished), [SyncNotice::Backfilled(2)]);
        let failed = json!({ "state": "failed", "message": "offline" });
        assert_eq!(
            sync_notices(&failed),
            [SyncNotice::Failed(Some("offline".into()))]
        );
        assert!(sync_notices(&json!({ "state": "pulling", "frames": 1 })).is_empty());
    }
}
