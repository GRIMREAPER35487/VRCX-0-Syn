//! `PurgeConfirmDialog` (`src/features/settings/components/settings-dialogs/`)
//! with `purgeAvatarFeedData` (`useSettingsMaintenanceActions.ts`): the
//! period to purge the avatar history for, then `appAvatarFeedHistoryCleanup`
//! and a restart. Only the confirm button runs it.

use std::time::Duration;

use chrono::{SecondsFormat, Utc};
use gpui::{div, prelude::*, AnyElement, App, Context, Entity, FontWeight, Window};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::forms::{field_description, label};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_xl, text, theme};

use super::host;
use crate::entity::actions::toast;
use crate::session::Session;
use crate::settings::advanced_ops;

const DIALOG: &str = "settings-purge";
const PREFIX: &str = "view.settings.advanced.advanced.database_cleanup";

/// `purgePeriodOptions`.
const PERIODS: [&str; 4] = ["180", "365", "730", "all"];

struct PurgeDialog {
    session: Entity<Session>,
    /// `purgePeriod`, default `'180'`.
    period: &'static str,
    /// `purgeInProgress`.
    in_progress: bool,
}

fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    448f32.min(f32::from(viewport.width) - 32.)
}

/// Opens the dialog (`setPurgeDialogOpen(true)`).
pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let dialog = cx.new(|_| PurgeDialog {
        session: session.clone(),
        period: PERIODS[0],
        in_progress: false,
    });
    let footer_dialog = dialog.clone();
    host::open(
        DIALOG,
        dialog,
        host::DialogSpec::popover(dialog_width).footer(move |_, cx| footer(&footer_dialog, cx)),
        window,
        cx,
    );
}

/// `purgeAvatarFeedData`.
fn purge(dialog: &Entity<PurgeDialog>, window: &mut Window, cx: &mut App) {
    let (session, period) = {
        let d = dialog.read(cx);
        (d.session.clone(), d.period)
    };
    let cutoff = (period != "all").then(|| {
        let days = period.parse::<i64>().unwrap_or(180);
        (Utc::now() - chrono::Duration::days(days)).to_rfc3339_opts(SecondsFormat::Millis, true)
    });
    dialog.update(cx, |d, cx| {
        d.in_progress = true;
        cx.notify();
    });
    host::set_busy(DIALOG, true, cx);
    let dialog = dialog.clone();
    let window_handle = window.window_handle();
    // `setDatabaseMaintenanceActive(true)`: the blocking maintenance dialog.
    super::system::database_upgrade::set_maintenance_active(true, window, cx);
    advanced_ops::call(
        &session,
        move |host| advanced_ops::avatar_feed_cleanup(host, cutoff),
        move |result, cx| {
            dialog.update(cx, |d, cx| {
                d.in_progress = false;
                cx.notify();
            });
            host::set_busy(DIALOG, false, cx);
            let _ = window_handle.update(cx, |_, window, cx| {
                super::system::database_upgrade::set_maintenance_active(false, window, cx)
            });
            match result {
                Ok(outcome) => {
                    let _ =
                        window_handle.update(cx, |_, window, cx| host::close(DIALOG, window, cx));
                    if outcome.get("status").and_then(|s| s.as_str()) == Some("optimizationFailed")
                    {
                        let error = outcome
                            .get("optimizationError")
                            .and_then(|e| e.as_str())
                            .unwrap_or("")
                            .to_string();
                        toast(
                            ToastKind::Warning,
                            t_with(
                                &format!("{PREFIX}.purge_optimization_failed"),
                                &[("error", error)],
                                cx,
                            ),
                            cx,
                        );
                        return;
                    }
                    toast(
                        ToastKind::Success,
                        t(&format!("{PREFIX}.purge_complete"), cx),
                        cx,
                    );
                    // `await 1500ms`, then `restartApplication()`.
                    cx.spawn(async move |cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(1500))
                            .await;
                        cx.update(|cx| cx.restart());
                    })
                    .detach();
                }
                Err(error) => toast(
                    ToastKind::Error,
                    t_with(&format!("{PREFIX}.purge_failed"), &[("error", error)], cx),
                    cx,
                ),
            }
        },
        cx,
    );
}

fn footer(dialog: &Entity<PurgeDialog>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let busy = dialog.read(cx).in_progress;
    let confirm = dialog.clone();
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(8.))
        .mx(px(-16.))
        .mb(px(-16.))
        .p(px(16.))
        .border_t_1()
        .border_color(p.get("border"))
        .bg(p.alpha("muted", 50.))
        .rounded_b(radius_xl())
        .child(
            Button::new("purge-cancel", t("confirm.cancel_button", cx))
                .variant(ButtonVariant::Outline)
                .disabled(busy)
                .on_click(|_, window, cx| host::close(DIALOG, window, cx)),
        )
        .child(
            Button::new(
                "purge-confirm",
                t(&format!("{PREFIX}.purge_confirm_button"), cx),
            )
            .variant(ButtonVariant::Destructive)
            .size(ButtonSize::Default)
            .icon("trash-2")
            .disabled(busy)
            .on_click(move |_, window, cx| purge(&confirm, window, cx)),
        )
        .into_any_element()
}

impl Render for PurgeDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let options: Vec<gpui::SharedString> = PERIODS
            .iter()
            .map(|value| t(&format!("{PREFIX}.purge_option_{value}"), cx))
            .collect();
        let selected = PERIODS.iter().position(|v| *v == self.period).unwrap_or(0);
        let paragraph =
            |key: &str, cx: &App| field_description(t(&format!("{PREFIX}.{key}"), cx), cx);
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
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t(&format!("{PREFIX}.purge_confirm_title"), cx)),
                    )
                    .child(field_description(
                        t(&format!("{PREFIX}.purge_confirm_alert"), cx),
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(paragraph("purge_confirm_description_1", cx))
                    .child(paragraph("purge_confirm_description_2", cx))
                    .child(paragraph("purge_confirm_description_3", cx))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .child(label(t(&format!("{PREFIX}.purge_older_than"), cx), cx))
                            .child(
                                Select::new("settings-purge-period", options, selected, 144.)
                                    .on_change(move |index, _, cx| {
                                        if let Some(value) = PERIODS.get(index) {
                                            this.update(cx, |d, cx| {
                                                d.period = value;
                                                cx.notify();
                                            });
                                        }
                                    }),
                            ),
                    ),
            )
    }
}
