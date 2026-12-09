//! `StatusPanel.tsx`: the connection header (address, version, health and
//! update notice), the VRChat login, the records and, from `webhook.rs`,
//! the webhook.

use gpui::{div, prelude::*, AnyElement, Context, Entity, FontWeight, SharedString};
use vrcx_0_native_kit::components::{separator, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{
    format_data_size, format_date_time, time_to_text, DateOptions, FormatStyle, TimeUnitLabels,
};
use vrcx_0_native_kit::extras::MONO;
use vrcx_0_native_kit::i18n::{current_locale, t, t_count, t_with};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::model::{HealthLevel, RecorderUpdate, Status};
use super::service::Action;
use super::{section_title, OfflineRecordDialog};
use crate::entity::text::date_prefs;

/// `RecorderUpdateNotice` and the docker command it shows.
const DOCKER_UPDATE_COMMAND: &str = "docker compose pull && docker compose up -d";

impl OfflineRecordDialog {
    /// `formatUnixTime`.
    pub(super) fn unix_time(&self, seconds: Option<i64>, cx: &Context<Self>) -> String {
        let Some(seconds) = seconds else {
            return "-".to_string();
        };
        let options = DateOptions::new()
            .date_style(FormatStyle::Medium)
            .time_style(FormatStyle::Short);
        format_date_time(
            seconds * 1000,
            &options,
            &date_prefs(self.session.read(cx)),
            None,
            "-",
        )
    }

    /// `StatRow`.
    fn stat_row(
        &self,
        label: impl Into<SharedString>,
        value: impl Into<SharedString>,
        warning: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        div()
            .flex()
            .justify_between()
            .gap(px(16.))
            .text_size(px(text::XS))
            .child(
                div()
                    .text_color(p.get("muted-foreground"))
                    .child(label.into()),
            )
            .child(
                div()
                    .when(warning, |el| el.text_color(p.get("status-askme")))
                    .child(value.into()),
            )
            .into_any_element()
    }

    /// `RecorderUpdateNotice`.
    fn update_notice(&self, update: &RecorderUpdate, cx: &Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let askme = p.get("status-askme");
        let muted = p.get("muted-foreground");
        match update {
            RecorderUpdate::Legacy => div()
                .text_size(px(text::XS))
                .text_color(askme)
                .child(t("offline_record.update.legacy", cx))
                .into_any_element(),
            RecorderUpdate::UpToDate => div().into_any_element(),
            RecorderUpdate::AvailableDocker { version } => div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .text_size(px(text::XS))
                .child(div().text_color(askme).child(t_with(
                    "offline_record.update.available",
                    &[("version", version.clone())],
                    cx,
                )))
                .child(
                    div()
                        .text_color(muted)
                        .child(t("offline_record.update.docker", cx)),
                )
                .child(
                    div()
                        .rounded(px(4.))
                        .bg(p.get("muted"))
                        .px(px(8.))
                        .py(px(6.))
                        .font_family(MONO)
                        .child(DOCKER_UPDATE_COMMAND),
                )
                .into_any_element(),
            RecorderUpdate::AvailableDownload { version, downloads } => div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .text_size(px(text::XS))
                .child(div().text_color(askme).child(t_with(
                    "offline_record.update.available",
                    &[("version", version.clone())],
                    cx,
                )))
                .child(
                    div()
                        .text_color(muted)
                        .child(t("offline_record.update.download", cx)),
                )
                .children(downloads.iter().enumerate().map(|(ix, (file, url))| {
                    let url = url.clone();
                    div()
                        .id(("offline-record-download", ix))
                        .w_auto()
                        .cursor_pointer()
                        .font_family(MONO)
                        .text_color(muted)
                        .hover(|s| s.text_color(p.get("foreground")))
                        .child(file.clone())
                        .on_click(move |_, _, cx| cx.open_url(&url))
                }))
                .into_any_element(),
        }
    }

    /// `ConnectionHeader`.
    fn connection_header(
        &self,
        address: &str,
        this: &Entity<Self>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let disconnect = this.clone();
        let current_user_id = self.current_user_id(cx);
        let health = super::model::resolve_health(self.probe.as_ref(), &current_user_id);
        let status = self.status();
        let update = status.and_then(super::model::resolve_recorder_update);
        let message = match &self.probe {
            Some(super::model::Probe::Unreachable(m))
            | Some(super::model::Probe::BadResponse(m)) => Some(m.clone()),
            _ => None,
        };
        let muted = p.get("muted-foreground");
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(8.))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(text::SM))
                                    .line_height(px(text::SM_LINE))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(address.to_string()),
                            )
                            .children(status.map(|s| {
                                div()
                                    .flex_none()
                                    .mt(px(vrcx_0_native_kit::theme::baseline_margins(
                                        &[(text::SM, text::SM_LINE), (text::XS, text::XS_LINE)],
                                        cx,
                                    )[1]))
                                    .text_size(px(text::XS))
                                    .line_height(px(text::XS_LINE))
                                    .text_color(muted)
                                    .child(format!("v{}", s.logger_version))
                            }))
                            .children(matches!(update, Some(RecorderUpdate::UpToDate)).then(
                                || {
                                    div()
                                        .flex_none()
                                        .mt(px(vrcx_0_native_kit::theme::baseline_margins(
                                            &[(text::SM, text::SM_LINE), (text::XS, text::XS_LINE)],
                                            cx,
                                        )[1]))
                                        .text_size(px(text::XS))
                                        .line_height(px(text::XS_LINE))
                                        .text_color(muted)
                                        .child(t("offline_record.update.up_to_date", cx))
                                },
                            )),
                    )
                    .children(health.map(|health| {
                        let dot = match health.level {
                            HealthLevel::Ok => p.get("status-online"),
                            HealthLevel::Warning => p.get("status-askme"),
                            HealthLevel::Error => p.get("status-busy"),
                        };
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(text::XS))
                            .child(div().size(px(8.)).flex_none().rounded_full().bg(dot))
                            .child(div().text_color(muted).child(t(health.message_key, cx)))
                    }))
                    .children(
                        update
                            .filter(|u| !matches!(u, RecorderUpdate::UpToDate))
                            .map(|u| self.update_notice(&u, cx)),
                    )
                    .children(message.map(|m| {
                        div()
                            .truncate()
                            .text_size(px(text::XS))
                            .text_color(muted)
                            .child(m)
                    })),
            )
            .child(
                Button::new(
                    "offline-record-disconnect",
                    t("offline_record.disconnect", cx),
                )
                .size(ButtonSize::Sm)
                .variant(ButtonVariant::Outline)
                .disabled(self.busy)
                .on_click(move |_, window, cx| {
                    disconnect.update(cx, |d, cx| d.disconnect(window, cx))
                }),
            )
            .into_any_element()
    }

    /// `LoginSection`.
    fn login_section(
        &self,
        status: &Status,
        this: &Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let (relogin, sign_out) = (this.clone(), this.clone());
        let session = self.session.read(cx);
        let display_name = match status.account_id.as_deref() {
            Some(id) if id == session.user_id.as_ref() => session
                .current_user
                .get("displayName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            _ => String::new(),
        };
        let account = status.account_id.clone().unwrap_or_default();
        let name = if !display_name.is_empty() {
            display_name.clone()
        } else if !account.is_empty() {
            account.clone()
        } else {
            "-".to_string()
        };
        let busy = self.busy;
        let form = self
            .relogin
            .then(|| self.login_form(&status.session, this, cx));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(section_title(t("offline_record.vrchat_login", cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(text::SM))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(name),
                            )
                            .children((!display_name.is_empty() && !account.is_empty()).then(
                                || {
                                    div()
                                        .truncate()
                                        .font_family(MONO)
                                        .text_size(px(text::XS))
                                        .text_color(muted)
                                        .child(account.clone())
                                },
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .gap(px(8.))
                            .child(
                                Button::new(
                                    "offline-record-relogin",
                                    t("offline_record.relogin", cx),
                                )
                                .size(ButtonSize::Sm)
                                .variant(ButtonVariant::Outline)
                                .disabled(busy)
                                .on_click(move |_, _, cx| {
                                    relogin.update(cx, |d, cx| {
                                        d.relogin = !d.relogin;
                                        cx.notify();
                                    })
                                }),
                            )
                            .child(
                                Button::new(
                                    "offline-record-sign-out",
                                    t("offline_record.sign_out", cx),
                                )
                                .size(ButtonSize::Sm)
                                .variant(ButtonVariant::Destructive)
                                .disabled(busy)
                                .on_click(move |_, window, cx| {
                                    sign_out.update(cx, |d, cx| d.sign_out(window, cx))
                                }),
                            ),
                    ),
            )
            .children(status.last_error.as_ref().map(|reason| {
                div()
                    .text_size(px(text::XS))
                    .text_color(muted)
                    .child(t_with(
                        "offline_record.last_error",
                        &[("reason", reason.clone())],
                        cx,
                    ))
            }))
            .children(form)
            .into_any_element()
    }

    /// `RecordSection`.
    fn record_section(
        &self,
        status: &Status,
        this: &Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let sync = this.clone();
        let locale = current_locale(cx);
        let range = match (status.oldest_unsynced_at, status.newest_unsynced_at) {
            (Some(oldest), Some(newest)) => format!(
                "{} - {}",
                self.unix_time(Some(oldest), cx),
                self.unix_time(Some(newest), cx)
            ),
            _ => "-".to_string(),
        };
        let labels = TimeUnitLabels {
            y: t("common.time_units.y", cx).to_string(),
            d: t("common.time_units.d", cx).to_string(),
            h: t("common.time_units.h", cx).to_string(),
            m: t("common.time_units.m", cx).to_string(),
            s: t("common.time_units.s", cx).to_string(),
        };
        let uptime = time_to_text(
            ((status.server_time - status.started_at) * 1000) as f64,
            false,
            &labels,
            " ",
        );
        let mut rows = vec![
            self.stat_row(t("offline_record.uptime", cx), uptime, false, cx),
            self.stat_row(
                t("offline_record.unsynced_frames", cx),
                status.unsynced_frames.to_string(),
                false,
                cx,
            ),
            self.stat_row(t("offline_record.unsynced_range", cx), range, false, cx),
            self.stat_row(
                t("offline_record.database_size", cx),
                format_data_size(status.database_bytes as f64, locale),
                false,
                cx,
            ),
        ];
        if let Some(available) = status.available_bytes {
            rows.push(self.stat_row(
                t("offline_record.available_space", cx),
                format_data_size(available as f64, locale),
                false,
                cx,
            ));
        }
        rows.push(self.stat_row(
            t("offline_record.last_pull", cx),
            self.unix_time(status.last_pull_at, cx),
            false,
            cx,
        ));
        if let Some((total, recent)) = self.history.as_ref().filter(|(total, _)| *total > 0) {
            rows.push(self.stat_row(
                t("offline_record.backfill_total", cx),
                total.to_string(),
                false,
                cx,
            ));
            for (at, inserted) in recent {
                rows.push(self.stat_row(
                    self.unix_time(Some(*at), cx),
                    t_count(
                        "offline_record.backfill_record",
                        i64::from(*inserted),
                        &[("count", inserted.to_string())],
                        cx,
                    ),
                    false,
                    cx,
                ));
            }
        }
        if status.dropped_unsynced_frames > 0 {
            rows.push(self.stat_row(
                t("offline_record.dropped_unsynced", cx),
                status.dropped_unsynced_frames.to_string(),
                true,
                cx,
            ));
        }
        if status.dropped_after_password_change > 0 {
            rows.push(self.stat_row(
                t("offline_record.dropped_after_password_change", cx),
                status.dropped_after_password_change.to_string(),
                true,
                cx,
            ));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(section_title(t("offline_record.records", cx)))
            .child(div().flex().flex_col().gap(px(6.)).children(rows))
            .children(status.storage_error.as_ref().map(|reason| {
                div()
                    .text_size(px(text::XS))
                    .text_color(p.get("status-askme"))
                    .child(t_with(
                        "offline_record.storage_error",
                        &[("reason", reason.clone())],
                        cx,
                    ))
            }))
            .child(
                div().flex().justify_end().child(
                    Button::new("offline-record-sync", t("offline_record.sync_now", cx))
                        .size(ButtonSize::Sm)
                        .variant(ButtonVariant::Outline)
                        .disabled(self.busy || status.unsynced_frames == 0)
                        .on_click(move |_, window, cx| {
                            sync.update(cx, |d, cx| {
                                d.run(Action::SyncNow, |_, _, _| {}, window, cx)
                            })
                        }),
                ),
            )
            .into_any_element()
    }

    /// `StatusPanel`.
    pub(super) fn status_panel(&self, this: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let address = self
            .settings
            .as_ref()
            .and_then(|s| s.address.clone())
            .unwrap_or_default();
        let header = self.connection_header(&address, this, cx);
        let mut panel = div().flex().flex_col().gap(px(20.)).child(header);
        if let Some(status) = self.status().cloned() {
            panel = panel
                .child(separator(cx))
                .child(self.login_section(&status, this, cx))
                .child(separator(cx))
                .child(self.record_section(&status, this, cx))
                .child(separator(cx))
                .child(self.webhook_section(&status, this, cx));
        }
        panel.into_any_element()
    }
}
