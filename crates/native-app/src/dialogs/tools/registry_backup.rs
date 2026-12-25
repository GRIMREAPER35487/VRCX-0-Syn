//! The registry backup (`RegistryBackupDialog.tsx`, `registryBackupService`):
//! the saved backups of VRChat's registry settings with the automatic
//! backup and restore-prompt switches, and create, restore, delete, save to
//! file, restore from file and reset (delete VRChat's registry folder).
//!
//! VRChat's registry changes only through the buttons the user presses; the
//! runtime also makes backups on its own, so the open list is read again.

use std::time::Duration;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, PathPromptOptions, Window};
use vrcx_0_application_game::RegistryBackupSnapshot;
use vrcx_0_native_kit::components::{Button, ButtonVariant, Switch};
use vrcx_0_native_kit::dates::{format_date_filter, DateFilter};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::user_facing_error;
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::scale::{css_size, px};
use vrcx_0_native_kit::theme::{radius_md, text, theme};
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use super::super::chrome::{footer, header, width_3xl};
use super::super::host;
use crate::entity::modal::{confirm, prompt_required, Confirm, Prompt};
use crate::entity::text::date_prefs;
use crate::revisions::{self, Topic};
use crate::session::Session;

const DIALOG: &str = "tools-registry-backup";

/// A `RegistryBackupSnapshot`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Backup {
    key: String,
    name: String,
    date: String,
}

struct RegistryDialog {
    session: Entity<Session>,
    backups: Vec<Backup>,
    selected_key: String,
    loading: bool,
    detail: String,
    auto_backup: bool,
    ask_restore: bool,
    /// `refreshRequestRef`: a newer refresh (or the dialog closing) wins.
    request: u64,
    closed: bool,
}

/// `formatBackupLabel`'s name part: the name, or "Backup".
fn backup_name(backup: &Backup, fallback: &str) -> String {
    if backup.name.is_empty() {
        fallback.to_string()
    } else {
        backup.name.clone()
    }
}

/// The key kept after a refresh: the current one if it is still listed,
/// else the first backup.
fn selection_after_refresh(current: &str, backups: &[Backup]) -> String {
    if backups.iter().any(|b| b.key == current) {
        current.to_string()
    } else {
        backups.first().map(|b| b.key.clone()).unwrap_or_default()
    }
}

/// The backups' snapshots.
fn snapshots<T>(list: Vec<T>, convert: impl Fn(T) -> (String, String, String)) -> Vec<Backup> {
    list.into_iter()
        .map(|item| {
            let (key, name, date) = convert(item);
            Backup { key, name, date }
        })
        .collect()
}

/// [`snapshots`] of the runtime's list.
fn runtime_snapshots(list: Vec<RegistryBackupSnapshot>) -> Vec<Backup> {
    snapshots(list, |b| (b.key, b.name, b.date))
}

impl RegistryDialog {
    fn selected(&self) -> Option<&Backup> {
        self.backups.iter().find(|b| b.key == self.selected_key)
    }

    /// `formatBackupLabel`.
    fn label(&self, backup: &Backup, cx: &App) -> String {
        format!(
            "{} - {}",
            backup_name(backup, &t("dialog.registry_backup.backup", cx)),
            self.date_text(backup, cx)
        )
    }

    /// The backup's long date, or "no data".
    fn date_text(&self, backup: &Backup, cx: &App) -> String {
        if backup.date.is_empty() {
            t("common.no_data", cx).to_string()
        } else {
            self.long_date(&backup.date, cx)
        }
    }

    fn long_date(&self, date: &str, cx: &App) -> String {
        format_date_filter(date, DateFilter::Long, &date_prefs(self.session.read(cx)))
    }

    /// `registryRestoreError`.
    fn error_detail(error: &str, cx: &App) -> String {
        let message = user_facing_error(error, "");
        t_with("message.registry.restore_failed", &[("error", message)], cx).to_string()
    }
}

/// Opens the dialog and lists the backups.
pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let dialog = cx.new(|_| RegistryDialog {
        session: session.clone(),
        backups: Vec::new(),
        selected_key: String::new(),
        loading: false,
        detail: String::new(),
        auto_backup: false,
        ask_restore: false,
        request: 0,
        closed: false,
    });
    let footer_dialog = dialog.clone();
    let close_dialog = dialog.clone();
    let mut spec =
        host::DialogSpec::popover(width_3xl).footer(move |_, cx| footer_bar(&footer_dialog, cx));
    spec.on_close = Some(Box::new(move |_, cx| {
        // `refreshRequestRef.current += 1`.
        close_dialog.update(cx, |d, _| {
            d.request += 1;
            d.closed = true;
        });
    }));
    host::open(DIALOG, dialog.clone(), spec, window, cx);
    refresh(&dialog, cx);
    follow(&dialog, cx);
}

/// How often the open dialog reads the list again: the runtime makes backups
/// on its own, without an event.
const FOLLOW: Duration = Duration::from_secs(5);

/// Reads the list again while the dialog is open, keeping the selection and
/// the detail.
fn follow(dialog: &Entity<RegistryDialog>, cx: &mut App) {
    let Some(backend) = dialog.read(cx).session.read(cx).backend.clone() else {
        return;
    };
    let dialog = dialog.downgrade();
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(FOLLOW).await;
        let Ok(request) = dialog.read_with(cx, |d, _| (!d.closed).then_some(d.request)) else {
            break;
        };
        let Some(request) = request else {
            break;
        };
        let list = backend
            .call(|h| h.registry_backup().list().map(runtime_snapshots).ok())
            .await
            .flatten();
        let Some(backups) = list else {
            continue;
        };
        let _ = dialog.update(cx, |d, cx| {
            // An action or a refresh of the dialog's own is newer.
            if d.request != request || d.loading || d.backups == backups {
                return;
            }
            d.selected_key = selection_after_refresh(&d.selected_key, &backups);
            d.backups = backups;
            cx.notify();
        });
    })
    .detach();
}

/// `refreshBackups`: the list and the two switches.
fn refresh(dialog: &Entity<RegistryDialog>, cx: &mut App) {
    let Some(backend) = dialog.read(cx).session.read(cx).backend.clone() else {
        return;
    };
    let request = dialog.update(cx, |d, cx| {
        d.request += 1;
        d.loading = true;
        d.detail.clear();
        cx.notify();
        d.request
    });
    let dialog = dialog.clone();
    cx.spawn(async move |cx| {
        let result = backend
            .call(|h| {
                let list = h
                    .registry_backup()
                    .list()
                    .map(runtime_snapshots)
                    .map_err(|e| e.to_string())?;
                Ok::<_, String>((
                    list,
                    h.config_bool("vrcRegistryAutoBackup", true),
                    h.config_bool("vrcRegistryAskRestore", true),
                ))
            })
            .await
            .unwrap_or_else(|| Err(String::new()));
        cx.update(|cx| {
            dialog.update(cx, |d, cx| {
                if d.request != request {
                    return;
                }
                match result {
                    Ok((backups, auto_backup, ask_restore)) => {
                        d.auto_backup = auto_backup;
                        d.ask_restore = ask_restore;
                        d.selected_key = selection_after_refresh(&d.selected_key, &backups);
                        if backups.is_empty() {
                            d.detail = t("common.no_data", cx).to_string();
                        }
                        d.backups = backups;
                    }
                    Err(error) => d.detail = RegistryDialog::error_detail(&error, cx),
                }
                d.loading = false;
                cx.notify();
            });
        });
    })
    .detach();
}

/// `setLoading(true)`, `setDetail(detail)`.
fn begin(dialog: &Entity<RegistryDialog>, detail: String, cx: &mut App) {
    dialog.update(cx, |d, cx| {
        d.loading = true;
        d.detail = detail;
        cx.notify();
    });
}

/// The selected backup and the detail "`label`: name" for acting on it.
fn selected_with_detail(
    dialog: &Entity<RegistryDialog>,
    label_key: &str,
    cx: &App,
) -> Option<(Backup, String)> {
    let selected = dialog.read(cx).selected().cloned()?;
    let detail = format!("{}: {}", t(label_key, cx), selected.name);
    Some((selected, detail))
}

/// The shared shape of the buttons: `setLoading(true)`, `setDetail(detail)`,
/// the work on the runtime, then `apply` with its result (or the error as
/// the detail), and `setLoading(false)`.
fn run<T: Send + 'static>(
    dialog: &Entity<RegistryDialog>,
    detail: String,
    work: impl FnOnce(&DesktopRuntimeHostState) -> Result<T, String> + Send + 'static,
    apply: impl FnOnce(&mut RegistryDialog, T, &mut Context<RegistryDialog>) + 'static,
    cx: &mut App,
) {
    let Some(backend) = dialog.read(cx).session.read(cx).backend.clone() else {
        return;
    };
    begin(dialog, detail, cx);
    let dialog = dialog.clone();
    cx.spawn(async move |cx| {
        let result = backend
            .call(work)
            .await
            .unwrap_or_else(|| Err(String::new()));
        cx.update(|cx| {
            if let Err(error) = &result {
                // `notifySQLiteError` for a failed command.
                crate::dialogs::system::report_sqlite_error(error, cx);
            }
            dialog.update(cx, |d, cx| {
                match result {
                    Ok(value) => apply(d, value, cx),
                    Err(error) => d.detail = RegistryDialog::error_detail(&error, cx),
                }
                d.loading = false;
                cx.notify();
            });
        });
    })
    .detach();
}

/// `handleAutoBackupChange` / `handleAskRestoreChange`: the switch, then
/// the config value (`setBool`).
fn set_flag(dialog: &Entity<RegistryDialog>, key: &'static str, value: bool, cx: &mut App) {
    let session = dialog.update(cx, |d, cx| {
        match key {
            "vrcRegistryAutoBackup" => d.auto_backup = value,
            _ => d.ask_restore = value,
        }
        cx.notify();
        d.session.clone()
    });
    session.update(cx, |s, cx| {
        s.set_config(vec![(key, value.to_string())], cx);
    });
}

/// `handleCreateBackup`: asks for a name, then creates the backup.
fn create(dialog: &Entity<RegistryDialog>, window: &mut Window, cx: &mut App) {
    let dialog = dialog.clone();
    let error = t("prompt.backup_name.input_error", cx);
    prompt_required(
        Prompt {
            title: t("prompt.backup_name.header", cx).to_string(),
            description: t("prompt.backup_name.description", cx).to_string(),
            input_value: "Backup".into(),
            ..Prompt::default()
        },
        // The web's prompt pattern is `/\S+/`: a blank name is refused.
        error,
        move |value, _, cx| {
            let Some(name) = value
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
            else {
                return;
            };
            let detail = t("dialog.registry_backup.backup", cx).to_string();
            run(
                &dialog,
                detail,
                move |h| {
                    h.registry_backup()
                        .create(&name)
                        .map(runtime_snapshots)
                        .map_err(|e| e.to_string())
                },
                |d, backups, cx| {
                    d.selected_key = backups.last().map(|b| b.key.clone()).unwrap_or_default();
                    d.backups = backups;
                    d.detail = t("common.actions.save", cx).to_string();
                    revisions::bump(Topic::ToolsStatus, cx);
                },
                cx,
            );
        },
        window,
        cx,
    );
}

/// `handleRestoreBackup`.
fn restore(dialog: &Entity<RegistryDialog>, cx: &mut App) {
    let Some((selected, detail)) =
        selected_with_detail(dialog, "dialog.registry_backup.restore", cx)
    else {
        return;
    };
    run(
        dialog,
        detail,
        move |h| {
            h.registry_backup()
                .restore(&selected.key)
                .map(|_| ())
                .map_err(|e| e.to_string())
        },
        |d, (), cx| d.detail = t("message.registry.restored", cx).to_string(),
        cx,
    );
}

/// `handleDeleteBackup`.
fn delete(dialog: &Entity<RegistryDialog>, cx: &mut App) {
    let Some((selected, detail)) =
        selected_with_detail(dialog, "dialog.registry_backup.delete", cx)
    else {
        return;
    };
    run(
        dialog,
        detail,
        move |h| {
            h.registry_backup()
                .delete(&selected.key)
                .map(runtime_snapshots)
                .map_err(|e| e.to_string())
        },
        |d, backups, cx| {
            d.selected_key = backups.first().map(|b| b.key.clone()).unwrap_or_default();
            d.backups = backups;
            d.detail = t("dialog.registry_backup.delete", cx).to_string();
            revisions::bump(Topic::ToolsStatus, cx);
        },
        cx,
    );
}

/// `handleSaveBackupToFile`: the backup's JSON, then a save dialog and the
/// file. The detail names the file, or says it was cancelled.
fn save_to_file(dialog: &Entity<RegistryDialog>, cx: &mut App) {
    let Some((selected, detail)) =
        selected_with_detail(dialog, "dialog.registry_backup.save_to_file", cx)
    else {
        return;
    };
    let Some(backend) = dialog.read(cx).session.read(cx).backend.clone() else {
        return;
    };
    begin(dialog, detail, cx);
    let dialog = dialog.clone();
    cx.spawn(async move |cx| {
        let export = backend
            .call(move |h| {
                h.registry_backup()
                    .prepare_export(&selected.key)
                    .map(|export| (export.file_name, export.json))
                    .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|| Err(String::new()));
        let outcome: Result<String, String> = match export {
            Ok((file_name, json)) => {
                let dir = std::env::var_os("USERPROFILE")
                    .or_else(|| std::env::var_os("HOME"))
                    .map(|home| std::path::PathBuf::from(home).join("Downloads"))
                    .filter(|p| p.is_dir())
                    .unwrap_or_else(|| std::path::PathBuf::from("."));
                let picked = cx.update(|cx| cx.prompt_for_new_path(&dir, Some(&file_name)));
                match picked.await {
                    Ok(Ok(Some(path))) => {
                        let written = path.clone();
                        backend
                            .call(move |_| {
                                vrcx_0_host_desktop::shell_actions::write_string_file(
                                    &written, &json,
                                )
                                .map_err(|e| e.to_string())
                            })
                            .await
                            .unwrap_or_else(|| Err(String::new()))
                            .map(|()| path.to_string_lossy().into_owned())
                    }
                    Ok(Err(error)) => Err(error.to_string()),
                    _ => Ok(String::new()),
                }
            }
            Err(error) => Err(error),
        };
        cx.update(|cx| {
            dialog.update(cx, |d, cx| {
                d.detail = match outcome {
                    Ok(path) if !path.is_empty() => {
                        format!("{}: {}", t("dialog.registry_backup.save_to_file", cx), path)
                    }
                    Ok(_) => t("common.actions.cancel", cx).to_string(),
                    Err(error) => RegistryDialog::error_detail(&error, cx),
                };
                d.loading = false;
                cx.notify();
            });
        });
    })
    .detach();
}

/// `handleRestoreFromFile`: a file dialog, then the file's backup is
/// restored.
fn restore_from_file(dialog: &Entity<RegistryDialog>, cx: &mut App) {
    let Some(backend) = dialog.read(cx).session.read(cx).backend.clone() else {
        return;
    };
    begin(
        dialog,
        t("dialog.registry_backup.restore_from_file", cx).to_string(),
        cx,
    );
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: None,
    });
    let dialog = dialog.clone();
    cx.spawn(async move |cx| {
        let outcome: Result<bool, String> = match receiver.await {
            Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                Some(path) => backend
                    .call(move |h| {
                        h.registry_backup()
                            .import_from_file(&path)
                            .map(|()| true)
                            .map_err(|e| e.to_string())
                    })
                    .await
                    .unwrap_or_else(|| Err(String::new())),
                None => Ok(false),
            },
            Ok(Err(error)) => Err(error.to_string()),
            _ => Ok(false),
        };
        cx.update(|cx| {
            dialog.update(cx, |d, cx| {
                d.detail = match outcome {
                    Ok(true) => t("message.registry.restored", cx).to_string(),
                    Ok(false) => t("common.actions.cancel", cx).to_string(),
                    Err(error) => RegistryDialog::error_detail(&error, cx),
                };
                d.loading = false;
                cx.notify();
            });
        });
    })
    .detach();
}

/// `handleDeleteRegistryFolder`: after a confirm, deletes VRChat's registry
/// settings folder.
fn delete_registry_folder(dialog: &Entity<RegistryDialog>, window: &mut Window, cx: &mut App) {
    let dialog = dialog.clone();
    confirm(
        Confirm {
            details: String::new(),
            title: t("confirm.title", cx).to_string(),
            description: t("confirm.delete_vrc_registry", cx).to_string(),
            confirm_text: t("common.actions.delete", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: true,
        },
        move |ok, _, cx| {
            if !ok {
                return;
            }
            let detail = t("dialog.registry_backup.reset", cx).to_string();
            run(
                &dialog,
                detail,
                |_| {
                    vrcx_0_host_desktop::vrchat_registry::delete_registry_folder()
                        .map_err(|e| e.to_string())
                },
                |d, (), cx| d.detail = t("message.registry.deleted", cx).to_string(),
                cx,
            );
        },
        window,
        cx,
    );
}

fn footer_bar(dialog: &Entity<RegistryDialog>, cx: &App) -> AnyElement {
    let (loading, has_selection) = {
        let d = dialog.read(cx);
        (d.loading, d.selected().is_some())
    };
    let button = |id: &'static str, key: &str, disabled: bool| {
        Button::new(id, t(key, cx))
            .variant(ButtonVariant::Outline)
            .disabled(disabled)
    };
    let (refresh_d, create_d, delete_d, save_d, from_file_d, reset_d, restore_d) = (
        dialog.clone(),
        dialog.clone(),
        dialog.clone(),
        dialog.clone(),
        dialog.clone(),
        dialog.clone(),
        dialog.clone(),
    );
    footer(
        vec![
            button("registry-refresh", "common.actions.refresh", loading)
                .on_click(move |_, _, cx| refresh(&refresh_d, cx))
                .into_any_element(),
            button("registry-backup", "dialog.registry_backup.backup", loading)
                .on_click(move |_, window, cx| create(&create_d, window, cx))
                .into_any_element(),
            button(
                "registry-delete",
                "dialog.registry_backup.delete",
                loading || !has_selection,
            )
            .on_click(move |_, _, cx| delete(&delete_d, cx))
            .into_any_element(),
            button(
                "registry-save-to-file",
                "dialog.registry_backup.save_to_file",
                loading || !has_selection,
            )
            .on_click(move |_, _, cx| save_to_file(&save_d, cx))
            .into_any_element(),
            button(
                "registry-restore-from-file",
                "dialog.registry_backup.restore_from_file",
                loading,
            )
            .on_click(move |_, _, cx| restore_from_file(&from_file_d, cx))
            .into_any_element(),
            Button::new("registry-reset", t("dialog.registry_backup.reset", cx))
                .variant(ButtonVariant::Destructive)
                .disabled(loading)
                .on_click(move |_, window, cx| delete_registry_folder(&reset_d, window, cx))
                .into_any_element(),
            Button::new("registry-restore", t("dialog.registry_backup.restore", cx))
                .disabled(loading || !has_selection)
                .on_click(move |_, _, cx| restore(&restore_d, cx))
                .into_any_element(),
        ],
        cx,
    )
}

impl RegistryDialog {
    /// A `Field orientation="horizontal"` with a `Switch`.
    fn switch_row(
        &self,
        this: &Entity<Self>,
        id: &'static str,
        key: &'static str,
        label_key: &str,
        checked: bool,
        cx: &App,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let (switch_this, label_this) = (this.clone(), this.clone());
        let loading = self.loading;
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .w_full()
            .when(loading, |el| el.opacity(0.5))
            .child(
                div()
                    .id(format!("{id}-label"))
                    .flex_1()
                    .text_size(px(text::SM))
                    .line_height(px(16.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(p.get("foreground"))
                    .when(!loading, |el| {
                        el.cursor_pointer().on_click(move |_, _, cx| {
                            set_flag(&label_this, key, !checked, cx);
                        })
                    })
                    .child(t(label_key, cx)),
            )
            .child(
                Switch::new(id, checked)
                    .disabled(loading)
                    .on_change(move |value, _, cx| set_flag(&switch_this, key, value, cx)),
            )
            .into_any_element()
    }
}

impl Render for RegistryDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let inner = (width_3xl(css_size(window.viewport_size())) - 32.).max(0.);

        // The two switches in a bordered group (`gap-3 rounded-md border p-3`).
        let switches = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .rounded(radius_md())
            .border_1()
            .border_color(p.get("border"))
            .p(px(12.))
            .child(self.switch_row(
                &this,
                "registry-auto-backup",
                "vrcRegistryAutoBackup",
                "dialog.registry_backup.auto_backup",
                self.auto_backup,
                cx,
            ))
            .child(self.switch_row(
                &this,
                "registry-ask-restore",
                "vrcRegistryAskRestore",
                "dialog.registry_backup.ask_to_restore",
                self.ask_restore,
                cx,
            ));

        // The backup `Select`, `w-fit`: as wide as its longest label.
        let labels: Vec<String> = self.backups.iter().map(|b| self.label(b, cx)).collect();
        let longest = labels.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f32;
        let width = (longest * 7.5 + 48.).clamp(160., inner.max(160.));
        let selected_ix = self
            .backups
            .iter()
            .position(|b| b.key == self.selected_key)
            .unwrap_or(0);
        let disabled = self.loading || self.backups.is_empty();
        let select: AnyElement = {
            // Nothing to show while loading or empty: the placeholder.
            let placeholder = if self.loading {
                t("common.loading", cx)
            } else {
                t("common.actions.select", cx)
            };
            let (this, keys) = (
                this,
                self.backups
                    .iter()
                    .map(|b| b.key.clone())
                    .collect::<Vec<_>>(),
            );
            div()
                .flex()
                .child(
                    Select::new("registry-backup-select", labels, selected_ix, width)
                        .placeholder(placeholder)
                        .disabled(disabled)
                        .on_change(move |index, _, cx| {
                            let Some(key) = keys.get(index) else {
                                return;
                            };
                            this.update(cx, |d, cx| {
                                d.selected_key = key.clone();
                                cx.notify();
                            });
                        }),
                )
                .into_any_element()
        };

        // The selected backup's name and date (`bg-muted/30 ... text-sm`).
        let info = self.selected().map(|backup| {
            let date = self.date_text(backup, cx);
            div()
                .rounded(radius_md())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.alpha("muted", 30.))
                .p(px(12.))
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .child(div().child(format!(
                    "{} {}",
                    t("dialog.registry_backup.name", cx),
                    backup.name
                )))
                .child(div().child(format!("{} {}", t("dialog.registry_backup.date", cx), date)))
        });

        let detail = (!self.detail.is_empty()).then(|| {
            let fallback = t_with(
                "message.registry.restore_failed",
                &[("error", String::new())],
                cx,
            );
            div()
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .text_color(p.get("muted-foreground"))
                .child(user_facing_error(&self.detail, &fallback))
        });

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(
                t("dialog.registry_backup.header", cx),
                gpui::SharedString::default(),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .child(switches)
                    .child(select)
                    .children(info)
                    .children(detail),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn backup(key: &str, name: &str) -> Backup {
        Backup {
            key: key.into(),
            name: name.into(),
            date: String::new(),
        }
    }

    #[test]
    fn a_nameless_backup_is_called_backup() {
        assert_eq!(backup_name(&backup("a", ""), "Backup"), "Backup");
        assert_eq!(backup_name(&backup("a", "Mine"), "Backup"), "Mine");
    }

    #[test]
    fn the_selection_survives_a_refresh_or_falls_to_the_first() {
        let list = vec![backup("a", "A"), backup("b", "B")];
        assert_eq!(selection_after_refresh("b", &list), "b");
        assert_eq!(selection_after_refresh("gone", &list), "a");
        assert_eq!(selection_after_refresh("a", &[]), "");
    }

    #[test]
    fn snapshots_keep_key_name_and_date() {
        let list = snapshots(vec![("k", "n", "d")], |(k, n, d)| {
            (k.into(), n.into(), d.into())
        });
        assert_eq!(
            list,
            vec![Backup {
                key: "k".into(),
                name: "n".into(),
                date: "d".into()
            }]
        );
    }
}
