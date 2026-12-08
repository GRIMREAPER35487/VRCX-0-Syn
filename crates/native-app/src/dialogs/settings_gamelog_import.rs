//! `GameLogImportDialog` (`src/features/settings/components/settings-dialogs/`):
//! the log files picked in the Advanced tab with their status, the consent
//! checkboxes for files of an unverified or another account, then
//! `appGameLogImport` and its per-file results. Only the Import button runs
//! the import.

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, FontWeight, SharedString, Window};
use serde_json::Value;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant, Checkbox};
use vrcx_0_native_kit::extras::MONO;
use vrcx_0_native_kit::forms::{field_description, label};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_xl, text, theme};

use super::host;
use crate::entity::actions::toast;
use crate::session::Session;
use crate::settings::advanced_ops;

const DIALOG: &str = "settings-gamelog-import";
const PREFIX: &str = "view.settings.advanced.advanced_ui.import_recovery.game_log";

/// A `GameLogImportFile`.
#[derive(Clone)]
struct ImportFile {
    path: String,
    file_name: String,
    /// `ready`, `accountUnverified`, `accountMismatch`, `liveFile`, `unreadable`.
    status: String,
    imported: bool,
    inserted: u64,
}

impl ImportFile {
    fn parse(value: &Value) -> Option<Self> {
        Some(Self {
            path: value.get("path")?.as_str()?.to_string(),
            file_name: value.get("fileName")?.as_str()?.to_string(),
            status: value.get("status")?.as_str()?.to_string(),
            imported: value.get("imported")?.as_bool()?,
            inserted: value.get("insertedCount")?.as_u64()?,
        })
    }
}

/// `statusKeys` (and `skippedStatusKeys` once results are shown).
fn status_key(status: &str, skipped: bool) -> &'static str {
    match (status, skipped) {
        ("ready", _) => "status_ready",
        ("accountUnverified", false) => "status_account_unverified",
        ("accountUnverified", true) => "status_account_unverified_skipped",
        ("accountMismatch", false) => "status_account_mismatch",
        ("accountMismatch", true) => "status_account_mismatch_skipped",
        ("liveFile", _) => "status_live_file",
        _ => "status_unreadable",
    }
}

struct ImportDialog {
    session: Entity<Session>,
    files: Vec<ImportFile>,
    unverified_account: bool,
    account_mismatch: bool,
    running: bool,
    results: Option<Vec<ImportFile>>,
}

fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    512f32.min(f32::from(viewport.width) - 32.)
}

/// Opens the dialog for the inspected `files` (`GameLogImportFile[]`, as
/// `game_log_inspect` returns them).
pub fn open(session: &Entity<Session>, files: &Value, window: &mut Window, cx: &mut App) {
    let files: Vec<ImportFile> = files
        .as_array()
        .map(|list| list.iter().filter_map(ImportFile::parse).collect())
        .unwrap_or_default();
    if files.is_empty() {
        return;
    }
    let dialog = cx.new(|_| ImportDialog {
        session: session.clone(),
        files,
        unverified_account: false,
        account_mismatch: false,
        running: false,
        results: None,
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

impl ImportDialog {
    /// `importable`.
    fn importable(&self) -> bool {
        self.files.iter().any(|f| {
            f.status == "ready"
                || (self.unverified_account && f.status == "accountUnverified")
                || (self.account_mismatch && f.status == "accountMismatch")
        })
    }

    fn has_status(&self, status: &str) -> bool {
        self.files.iter().any(|f| f.status == status)
    }

    /// `fileLabel`.
    fn file_label(&self, file: &ImportFile, cx: &App) -> SharedString {
        if file.imported {
            return if file.inserted > 0 {
                t_with(
                    &format!("{PREFIX}.inserted"),
                    &[("count", file.inserted.to_string())],
                    cx,
                )
            } else {
                t(&format!("{PREFIX}.nothing_new"), cx)
            };
        }
        t(
            &format!(
                "{PREFIX}.{}",
                status_key(&file.status, self.results.is_some())
            ),
            cx,
        )
    }
}

/// `runImport`.
fn run_import(dialog: &Entity<ImportDialog>, cx: &mut App) {
    let (session, paths, unverified, mismatch) = {
        let d = dialog.read(cx);
        (
            d.session.clone(),
            d.files.iter().map(|f| f.path.clone()).collect::<Vec<_>>(),
            d.unverified_account,
            d.account_mismatch,
        )
    };
    dialog.update(cx, |d, cx| {
        d.running = true;
        cx.notify();
    });
    let dialog = dialog.clone();
    advanced_ops::call(
        &session,
        move |host| advanced_ops::game_log_import(host, paths, unverified, mismatch),
        move |result, cx| {
            let failed = result.as_ref().err().cloned();
            dialog.update(cx, |d, cx| {
                d.running = false;
                if let Ok(files) = &result {
                    d.results = Some(
                        files
                            .as_array()
                            .map(|list| list.iter().filter_map(ImportFile::parse).collect())
                            .unwrap_or_default(),
                    );
                }
                cx.notify();
            });
            if let Some(error) = failed {
                toast(
                    ToastKind::Error,
                    format!("{}: {error}", t(&format!("{PREFIX}.failed"), cx)),
                    cx,
                );
            }
        },
        cx,
    );
}

fn footer(dialog: &Entity<ImportDialog>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let d = dialog.read(cx);
    let (running, done, importable) = (d.running, d.results.is_some(), d.importable());
    let import = dialog.clone();
    let bar = div()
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
        .rounded_b(radius_xl());
    if done {
        return bar
            .child(
                Button::new("gamelog-import-done", t(&format!("{PREFIX}.done"), cx))
                    .on_click(|_, window, cx| host::close(DIALOG, window, cx)),
            )
            .into_any_element();
    }
    bar.child(
        Button::new("gamelog-import-cancel", t("confirm.cancel_button", cx))
            .variant(ButtonVariant::Outline)
            .disabled(running)
            .on_click(|_, window, cx| host::close(DIALOG, window, cx)),
    )
    .child(
        Button::new("gamelog-import-run", t(&format!("{PREFIX}.import"), cx))
            .disabled(running || !importable)
            .on_click(move |_, _, cx| run_import(&import, cx)),
    )
    .into_any_element()
}

/// `ConsentField`: a warning over a checkbox with its label.
#[allow(clippy::too_many_arguments)]
fn consent_field(
    id: &'static str,
    warning: SharedString,
    label_text: SharedString,
    checked: bool,
    disabled: bool,
    destructive: bool,
    on_change: impl Fn(bool, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .text_size(px(text::SM))
        .child(
            div()
                .text_color(p.get(if destructive {
                    "destructive"
                } else {
                    "muted-foreground"
                }))
                .child(warning),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    Checkbox::new(id, checked)
                        .disabled(disabled)
                        .on_change(move |value, _, cx| on_change(value, cx)),
                )
                .child(label(label_text, cx)),
        )
        .into_any_element()
}

impl Render for ImportDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let results = self.results.is_some();
        let rows: Vec<AnyElement> = self
            .results
            .as_ref()
            .unwrap_or(&self.files)
            .iter()
            .map(|file| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(MONO)
                            .text_size(px(text::XS))
                            .child(file.file_name.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(text::XS))
                            .text_color(p.get("muted-foreground"))
                            .child(self.file_label(file, cx)),
                    )
                    .into_any_element()
            })
            .collect();

        let this = cx.entity();
        let mut body = div().flex().flex_col().gap(px(16.));
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(px(text::BASE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t(&format!("{PREFIX}.dialog_title"), cx)),
                )
                .child(field_description(
                    t(&format!("{PREFIX}.integrity_notice"), cx),
                    cx,
                )),
        );
        if !results {
            let running = self.running;
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .text_size(px(text::SM))
                    .text_color(p.get("muted-foreground"))
                    .child(t(&format!("{PREFIX}.backup_notice"), cx))
                    .child(
                        // `openBackup`: closes this dialog; the profile
                        // backup tool has no native dialog to open yet.
                        Button::new(
                            "gamelog-import-backup",
                            t(&format!("{PREFIX}.open_backup"), cx),
                        )
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .text_color(p.get("muted-foreground"))
                        .disabled(running)
                        .on_click(|_, window, cx| host::close(DIALOG, window, cx)),
                    ),
            );
        }
        body = body.child(
            ScrollArea::new("gamelog-import-files")
                .max_h(px(256.))
                .child(div().flex().flex_col().gap(px(4.)).children(rows)),
        );
        if !results && self.has_status("accountUnverified") {
            let this = this.clone();
            body = body.child(consent_field(
                "game-log-import-confirm-unverified",
                t(&format!("{PREFIX}.unverified_warning"), cx),
                t(&format!("{PREFIX}.confirm_unverified"), cx),
                self.unverified_account,
                self.running,
                false,
                move |value, cx| {
                    this.update(cx, |d, cx| {
                        d.unverified_account = value;
                        cx.notify();
                    })
                },
                cx,
            ));
        }
        if !results && self.has_status("accountMismatch") {
            let this = this.clone();
            body = body.child(consent_field(
                "game-log-import-confirm-mismatch",
                t(&format!("{PREFIX}.mismatch_warning"), cx),
                t(&format!("{PREFIX}.confirm_mismatch"), cx),
                self.account_mismatch,
                self.running,
                true,
                move |value, cx| {
                    this.update(cx, |d, cx| {
                        d.account_mismatch = value;
                        cx.notify();
                    })
                },
                cx,
            ));
        }
        if self
            .results
            .as_ref()
            .is_some_and(|r| r.iter().any(|f| f.inserted > 0))
        {
            body = body.child(field_description(t(&format!("{PREFIX}.done_hint"), cx), cx));
        }
        body
    }
}
