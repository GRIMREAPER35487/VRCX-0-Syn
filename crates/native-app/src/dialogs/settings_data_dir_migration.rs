//! `DataDirMigrationDialog` (`src/components/hosts/system-dialogs/`), which the
//! Advanced tab opens from "Change folder" and "Restore default" with the
//! planned move: the new folder, the mode radios (keep data, use the data
//! already there, start fresh), the space summary and warnings, then
//! `appRequestDataDirMigration`, its progress (the runtime's status, polled)
//! and "Restart now". Only the start button begins a move. Once a move has
//! closed the database, restarting is the only way on.

use std::time::Duration;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, FontWeight, Window};
use serde_json::Value;
use vrcx_0_native_kit::components::{icon, progress, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::extras::MONO;
use vrcx_0_native_kit::forms::field_description;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::chrome::{band, width_lg};
use super::host;
use super::settings_integration_ui::open_backup_tool;
use crate::entity::actions::toast;
use crate::session::Session;
use crate::settings::advanced_ops;

const DIALOG: &str = "settings-data-dir-migration";

/// `formatDataDirMigrationBytes`: megabytes, or gigabytes from 1 GiB, to one
/// decimal.
pub fn format_bytes(bytes: u64) -> String {
    let gigabytes = bytes >= 1024 * 1024 * 1024;
    let value = bytes as f64
        / if gigabytes {
            1024f64.powi(3)
        } else {
            1024f64.powi(2)
        };
    let text = format!("{:.1}", (value * 10.).round() / 10.);
    let text = text.strip_suffix(".0").unwrap_or(&text);
    format!("{text} {}", if gigabytes { "GB" } else { "MB" })
}

/// `dataDirectoryPathForDisplay`: the Windows extended-path prefixes removed.
pub fn path_for_display(value: Option<&str>) -> String {
    match value {
        None | Some("") => "-".to_string(),
        Some(v) => {
            if let Some(rest) = v.strip_prefix(r"\\?\UNC\") {
                format!(r"\\{rest}")
            } else if let Some(rest) = v.strip_prefix(r"\\?\") {
                rest.to_string()
            } else {
                v.to_string()
            }
        }
    }
}

struct MigrationDialog {
    session: Entity<Session>,
    target_path: String,
    required_bytes: u64,
    available_bytes: u64,
    /// `empty`, `existingProfile` or `foreignContent`.
    target_state: String,
    /// `migrate`, `adoptExisting` or `freshStart`.
    mode: &'static str,
    /// The runtime's `DataDirMigrationStatus`.
    state: String,
    phase: Option<String>,
    percent: Option<u64>,
    submitting: bool,
    /// The move closed the database: the dialog stays until the restart.
    restart_required: bool,
    closed: bool,
}

/// Opens the dialog for `plan` (`useDataDirMigrationStore.openDialog`).
/// `closed` runs once the dialog is gone: a folder switched to with "Restart
/// later" is pending from then on.
pub fn open_then(
    session: &Entity<Session>,
    plan: &Value,
    closed: impl FnOnce(&mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let dialog = cx.new(|_| MigrationDialog {
        session: session.clone(),
        target_path: plan
            .get("targetPath")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        required_bytes: plan
            .get("requiredBytes")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        available_bytes: plan
            .get("availableBytes")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        target_state: plan
            .get("targetState")
            .and_then(Value::as_str)
            .unwrap_or("empty")
            .to_string(),
        mode: "migrate",
        state: "idle".into(),
        phase: None,
        percent: None,
        submitting: false,
        restart_required: false,
        closed: false,
    });
    let footer_dialog = dialog.clone();
    let close_dialog = dialog.clone();
    let mut spec = host::DialogSpec::popover(width_lg).footer(move |_, cx| {
        // Escape, the backdrop and the X are ignored while the move runs and
        // while the database is closed.
        let busy = footer_dialog.read(cx).busy();
        host::set_busy(DIALOG, busy, cx);
        footer(&footer_dialog, cx)
    });
    spec.on_close = Some(Box::new(move |_, cx| {
        let restart = close_dialog.update(cx, |d, _| {
            d.closed = true;
            d.restart_required
        });
        closed(cx);
        // Signing out closes even a busy dialog.
        if restart {
            cx.restart();
        }
    }));
    host::open(DIALOG, dialog, spec, window, cx);
}

impl MigrationDialog {
    fn cancelling(&self) -> bool {
        self.state == "cancelling"
    }

    /// The runtime reports the move as in progress.
    fn move_running(&self) -> bool {
        self.state == "running" || self.cancelling()
    }

    fn running(&self) -> bool {
        self.submitting || self.move_running()
    }

    /// The dialog must not be dismissed.
    fn busy(&self) -> bool {
        self.running() || self.restart_required
    }

    fn completed(&self) -> bool {
        self.state == "completed"
    }

    fn insufficient_space(&self) -> bool {
        self.available_bytes < self.required_bytes
    }

    /// `canStart`.
    fn can_start(&self) -> bool {
        self.mode != "migrate" || !self.insufficient_space()
    }

    /// `applyStatus`.
    fn apply_status(&mut self, status: &Value) {
        self.state = status
            .get("state")
            .and_then(Value::as_str)
            .unwrap_or("idle")
            .to_string();
        self.phase = status
            .get("phase")
            .and_then(Value::as_str)
            .map(str::to_string);
        self.percent = status.get("percent").and_then(Value::as_u64);
    }
}

/// The outcome's `accepted` flag.
fn accepted(outcome: &Value) -> bool {
    outcome.get("accepted").and_then(Value::as_bool) == Some(true)
}

/// Whether the move left the database closed (see `data_dir_request`).
fn database_closed(outcome: &Value) -> bool {
    outcome.get("databaseClosed").and_then(Value::as_bool) == Some(true)
}

/// `dataDirMigrationErrorKey` of an outcome's `error.code`.
fn error_text(outcome: &Value, cx: &App) -> String {
    match outcome
        .get("error")
        .and_then(|e| e.get("code"))
        .and_then(Value::as_str)
    {
        Some(code) => t(&format!("data_dir_migration.error.{code}"), cx).to_string(),
        None => t("data_dir_migration.error.io", cx).to_string(),
    }
}

/// Reads the runtime's status every 400 ms until the move is no longer
/// running (the TSX gets the same from the status event). It runs beside the
/// request, which only returns once the copy is over.
fn poll(dialog: Entity<MigrationDialog>, cx: &mut App) {
    let session = dialog.read(cx).session.clone();
    advanced_ops::call(
        &session,
        advanced_ops::data_dir_status,
        move |result, cx| {
            let keep_polling = dialog.update(cx, |d, cx| {
                // A read that comes in after the outcome is out of date.
                if let (true, Ok(status)) = (d.running(), &result) {
                    d.apply_status(status);
                }
                cx.notify();
                !d.closed && d.running()
            });
            if keep_polling {
                cx.spawn(async move |cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(400))
                        .await;
                    cx.update(|cx| poll(dialog, cx));
                })
                .detach();
            }
        },
        cx,
    );
}

/// `startMigration`.
fn start(dialog: &Entity<MigrationDialog>, cx: &mut App) {
    let (session, path, mode) = {
        let d = dialog.read(cx);
        if !d.can_start() {
            return;
        }
        (d.session.clone(), d.target_path.clone(), d.mode)
    };
    dialog.update(cx, |d, cx| {
        d.submitting = true;
        d.state = "idle".into();
        d.phase = None;
        d.percent = None;
        cx.notify();
    });
    host::set_busy(DIALOG, true, cx);
    let dialog = dialog.clone();
    let polled = dialog.clone();
    advanced_ops::call(
        &session,
        move |host| advanced_ops::data_dir_request(host, path, mode),
        move |result, cx| {
            let busy = dialog.update(cx, |d, cx| {
                d.submitting = false;
                if let Ok(outcome) = &result {
                    if let Some(status) = outcome.get("status") {
                        d.apply_status(status);
                    }
                    d.restart_required = database_closed(outcome);
                }
                cx.notify();
                d.busy()
            });
            host::set_busy(DIALOG, busy, cx);
            match result {
                Ok(outcome) => {
                    if !accepted(&outcome) {
                        toast(ToastKind::Error, error_text(&outcome, cx), cx);
                    }
                }
                Err(error) => toast(ToastKind::Error, error, cx),
            }
        },
        cx,
    );
    poll(polled, cx);
}

/// `cancelMigration`.
fn cancel(dialog: &Entity<MigrationDialog>, cx: &mut App) {
    let session = dialog.read(cx).session.clone();
    let dialog = dialog.clone();
    advanced_ops::call(
        &session,
        advanced_ops::data_dir_cancel,
        move |result, cx| match result {
            Ok(outcome) => {
                if let Some(status) = outcome.get("status") {
                    dialog.update(cx, |d, cx| {
                        d.apply_status(status);
                        cx.notify();
                    });
                }
                if !accepted(&outcome) && outcome.get("error").is_some() {
                    toast(ToastKind::Error, error_text(&outcome, cx), cx);
                }
            }
            Err(error) => toast(ToastKind::Error, error, cx),
        },
        cx,
    );
}

fn footer(dialog: &Entity<MigrationDialog>, cx: &App) -> AnyElement {
    let d = dialog.read(cx);
    let (running, completed, can_start) = (d.running(), d.completed(), d.can_start());
    let restart_required = d.restart_required;
    let copying = d.phase.as_deref() == Some("copying");
    let cancelling = d.cancelling();
    let start_key = match d.mode {
        "adoptExisting" => "data_dir_migration.start_existing",
        "freshStart" => "data_dir_migration.start_fresh",
        _ => "data_dir_migration.start",
    };
    let (cancel_dialog, go_dialog) = (dialog.clone(), dialog.clone());
    let bar = band(cx).flex_wrap().justify_end();
    if running {
        return bar
            .child(
                Button::new(
                    "data-dir-cancel",
                    t(
                        if cancelling {
                            "data_dir_migration.cancelling"
                        } else {
                            "common.actions.cancel"
                        },
                        cx,
                    ),
                )
                .variant(ButtonVariant::Outline)
                .disabled(!copying || cancelling)
                .on_click(move |_, _, cx| cancel(&cancel_dialog, cx)),
            )
            .into_any_element();
    }
    if restart_required {
        return bar
            .child(
                Button::new("data-dir-go", t("data_dir_migration.restart_now", cx))
                    .on_click(|_, _, cx| cx.restart()),
            )
            .into_any_element();
    }
    bar.child(
        Button::new(
            "data-dir-close",
            t(
                if completed {
                    "data_dir_migration.restart_later"
                } else {
                    "common.actions.cancel"
                },
                cx,
            ),
        )
        .variant(ButtonVariant::Outline)
        .on_click(|_, window, cx| host::close(DIALOG, window, cx)),
    )
    .child(
        Button::new(
            "data-dir-go",
            t(
                if completed {
                    "data_dir_migration.restart_now"
                } else {
                    start_key
                },
                cx,
            ),
        )
        .disabled(!completed && !can_start)
        .on_click(move |_, _, cx| {
            if completed {
                // `restartApplication`.
                cx.restart();
            } else {
                start(&go_dialog, cx);
            }
        }),
    )
    .into_any_element()
}

impl Render for MigrationDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let running = self.running();
        let completed = self.completed();
        // A failed move that left the database closed.
        let stranded = self.restart_required && !completed && !running;
        let (title_key, description_key) = if stranded {
            (
                "data_dir_migration.completed_title",
                "data_dir_migration.error.pointerCommitFailed",
            )
        } else if completed {
            (
                "data_dir_migration.completed_title",
                "data_dir_migration.completed_description",
            )
        } else if running {
            (
                "data_dir_migration.running_title",
                "data_dir_migration.running_description",
            )
        } else {
            ("data_dir_migration.title", "data_dir_migration.description")
        };

        let mut body = div().flex().flex_col().gap(px(16.)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(px(text::BASE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t(title_key, cx)),
                )
                .child(field_description(t(description_key, cx), cx)),
        );

        // The new folder.
        let mut folder = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .min_w_0()
            .child(
                div()
                    .text_size(px(text::XS))
                    .text_color(p.get("muted-foreground"))
                    .child(t("data_dir_migration.new_folder", cx)),
            )
            .child(
                div()
                    .font_family(MONO)
                    .text_size(px(text::SM))
                    .child(path_for_display(Some(&self.target_path))),
            );
        if !running && !completed && !stranded && self.target_state == "foreignContent" {
            folder = folder.child(
                div()
                    .text_size(px(text::XS))
                    .text_color(p.get("muted-foreground"))
                    .child(t("data_dir_migration.target.foreignContent", cx)),
            );
        }
        body = body.child(
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .p(px(12.))
                .rounded(radius_md())
                .bg(p.alpha("muted", 30.))
                .child(icon("folder-open", 16., p.get("muted-foreground")))
                .child(folder),
        );

        if running {
            let copying = self.phase.as_deref() == Some("copying");
            let percent = copying.then(|| self.percent.unwrap_or(0));
            let phase_key = format!(
                "data_dir_migration.phase.{}",
                self.phase.as_deref().unwrap_or("preparing")
            );
            let mut status = div().flex().flex_col().gap(px(12.)).py(px(8.)).child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .text_size(px(text::SM))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(if self.cancelling() {
                                t("data_dir_migration.cancelling", cx)
                            } else {
                                t(&phase_key, cx)
                            }),
                    )
                    .children(percent.map(|v| {
                        div()
                            .text_color(p.get("muted-foreground"))
                            .child(format!("{v}%"))
                    })),
            );
            if let Some(v) = percent {
                status = status.child(progress(v as f32, 472., cx));
            }
            body = body.child(status);
        }

        if !running && !completed && !stranded {
            let modes = [
                ("migrate", "data_dir_migration.mode.migrate"),
                if self.target_state == "existingProfile" {
                    ("adoptExisting", "data_dir_migration.mode.adoptExisting")
                } else {
                    ("freshStart", "data_dir_migration.mode.freshStart")
                },
            ];
            let this = cx.entity();
            let options = modes.into_iter().map(|(value, label_key)| {
                let selected = self.mode == value;
                let this = this.clone();
                let description = if value == "migrate" {
                    t("data_dir_migration.contents_notice", cx)
                } else {
                    t(&format!("data_dir_migration.mode_description.{value}"), cx)
                };
                div()
                    .id(gpui::ElementId::from(gpui::SharedString::from(format!(
                        "data-dir-mode-{value}"
                    ))))
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .p(px(12.))
                    .rounded(radius_md())
                    .border_1()
                    .border_color(if selected {
                        p.get("primary")
                    } else {
                        p.get("border")
                    })
                    .when(selected, |d| d.bg(p.alpha("primary", 5.)))
                    .cursor_pointer()
                    .hover(|s| s.bg(p.get("accent")))
                    .on_click(move |_, _, cx| {
                        this.update(cx, |d, cx| {
                            d.mode = value;
                            cx.notify();
                        })
                    })
                    .child(
                        div()
                            .mt(px(2.))
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(16.))
                            .rounded_full()
                            .border_1()
                            .border_color(if selected {
                                p.get("primary")
                            } else {
                                p.get("input")
                            })
                            .when(selected, |d| {
                                d.bg(p.get("primary")).child(
                                    div()
                                        .size(px(6.))
                                        .rounded_full()
                                        .bg(p.get("primary-foreground")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(text::SM))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(t(label_key, cx)),
                            )
                            .child(
                                div()
                                    .text_size(px(text::XS))
                                    .text_color(p.get("muted-foreground"))
                                    .child(description),
                            ),
                    )
            });
            let mut details = div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .text_size(px(text::SM))
                .child(div().flex().flex_col().gap(px(8.)).children(options));
            if self.mode == "migrate" {
                let mut space = div().flex().flex_col().gap(px(8.)).child(
                    div()
                        .text_size(px(text::XS))
                        .text_color(p.get("muted-foreground"))
                        .child(t_with(
                            "data_dir_migration.space_summary",
                            &[
                                ("required", format_bytes(self.required_bytes)),
                                ("available", format_bytes(self.available_bytes)),
                            ],
                            cx,
                        )),
                );
                if self.insufficient_space() {
                    space = space.child(
                        div()
                            .text_color(p.get("destructive"))
                            .child(t("data_dir_migration.insufficient_space", cx)),
                    );
                }
                if self.target_state == "existingProfile" {
                    space = space.child(
                        div()
                            .text_size(px(text::XS))
                            .text_color(p.get("destructive"))
                            .child(t("data_dir_migration.target.existingProfile", cx)),
                    );
                }
                details = details.child(space);
            }
            details = details
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(8.))
                        .child(div().mt(px(2.)).child(icon(
                            "triangle-alert",
                            16.,
                            p.get("destructive"),
                        )))
                        .child(
                            div()
                                .text_size(px(text::XS))
                                .text_color(p.get("destructive"))
                                .child(t("data_dir_migration.unsupported_storage_warning", cx)),
                        ),
                )
                .child(
                    // `closeDialog` + `setSystemHostOpen('profileBackupOpen')`.
                    Button::new(
                        "data-dir-backup",
                        t("data_dir_migration.create_backup_first", cx),
                    )
                    .variant(ButtonVariant::Link)
                    .size(ButtonSize::Sm)
                    .text_color(p.get("muted-foreground"))
                    .on_click(|_, window, cx| {
                        host::close(DIALOG, window, cx);
                        open_backup_tool(window, cx);
                    }),
                );
            body = body.child(details);
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_the_outcome_flags() {
        let outcome = json!({ "accepted": true, "databaseClosed": true });
        assert!(accepted(&outcome));
        assert!(database_closed(&outcome));
        assert!(!database_closed(&json!({ "databaseClosed": false })));
        assert!(!database_closed(&json!({})));
    }
}
