//! `AppLauncherDialog` (`AppLauncherDialog.tsx`): the apps VRCX-0 starts
//! with the game (the global switch, the entry table and the selected
//! entry's details). Entries save as they are edited
//! (`appAppLauncherEntriesSet`, `appAppLauncherEnabledSet`); nothing here
//! starts or stops an app, and a picked target is only recorded.
//!
//! The `appLauncherSnapshot` event is not forwarded to the app session, so
//! the snapshot is read again every two seconds while the dialog is open.

use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, PathPromptOptions, SharedString,
    Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::Value;
use vrcx_0_host_desktop::auto_launch::{
    picked_app_launcher_target, AppLauncherEntry, AppLauncherEntryKind, AppLauncherPickedTarget,
    AppLauncherRunPolicy, AppLauncherScope, AppLauncherStopPolicy,
};
use vrcx_0_native_kit::components::{
    separator, Button, ButtonSize, ButtonVariant, Switch, SwitchSize, ToggleGroup,
    ToggleGroupVariant,
};
use vrcx_0_native_kit::extras::MONO;
use vrcx_0_native_kit::forms::{field_description, field_error, label, NumberField};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::{input_state, TextInput};
use vrcx_0_native_kit::layout::{user_facing_error, Empty, ScrollArea};
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{radius_lg, text, theme};

use super::super::chrome::width;
use super::super::host;
use super::export_lists::dialog_header;
use crate::entity::actions::toast;
use crate::entity::modal::{confirm, Confirm};
use crate::revisions::{self, Topic};
use crate::session::Session;
use crate::settings::advanced_ops::Host;

const DIALOG: &str = "tool-app-launcher";
/// `MAX_LAUNCH_DELAY_SECONDS`.
const MAX_LAUNCH_DELAY_SECONDS: f64 = 4_294_967_295.0;
const POLL: Duration = Duration::from_secs(2);

// ------------------------------------------------------------------- Model

/// `normalizeLaunchDelaySeconds`.
pub fn normalize_launch_delay_seconds(value: f64) -> u32 {
    if !value.is_finite() {
        return 0;
    }
    value.trunc().clamp(0., MAX_LAUNCH_DELAY_SECONDS) as u32
}

/// `normalizeEntry`.
pub fn normalize_entry(entry: AppLauncherEntry) -> AppLauncherEntry {
    let local = entry.kind == AppLauncherEntryKind::LocalApp;
    let run_as_administrator = local && entry.run_as_administrator;
    let stop_policy = if entry.kind == AppLauncherEntryKind::SteamApp || run_as_administrator {
        AppLauncherStopPolicy::KeepRunning
    } else {
        entry.stop_policy
    };
    let trimmed = |value: &Option<String>| {
        value
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };
    AppLauncherEntry {
        name: entry.name.trim().to_string(),
        target: entry.target.trim().to_string(),
        args: if local {
            entry.args.clone()
        } else {
            String::new()
        },
        launch_delay_seconds: normalize_launch_delay_seconds(f64::from(entry.launch_delay_seconds)),
        stop_policy,
        run_as_administrator,
        process_name: trimmed(&entry.process_name),
        working_directory: if local {
            trimmed(&entry.working_directory)
        } else {
            None
        },
        ..entry
    }
}

/// `createDefaultEntry`, with a fresh id.
pub fn default_entry(kind: AppLauncherEntryKind, id: String) -> AppLauncherEntry {
    AppLauncherEntry {
        id,
        enabled: true,
        name: String::new(),
        kind,
        scope: AppLauncherScope::All,
        target: String::new(),
        args: String::new(),
        launch_delay_seconds: 0,
        run_policy: AppLauncherRunPolicy::Always,
        stop_policy: AppLauncherStopPolicy::KeepRunning,
        run_as_administrator: false,
        process_name: Some(String::new()),
        working_directory: None,
    }
}

/// `shortTarget`.
pub fn short_target(entry: &AppLauncherEntry) -> String {
    if entry.kind == AppLauncherEntryKind::SteamApp {
        if entry.target.is_empty() {
            String::new()
        } else {
            format!("steam:{}", entry.target)
        }
    } else {
        entry.target.clone()
    }
}

/// `applyPickedTarget`.
pub fn apply_picked_target(
    entry: &AppLauncherEntry,
    picked: &AppLauncherPickedTarget,
) -> AppLauncherEntry {
    let local = picked.kind == AppLauncherEntryKind::LocalApp;
    let was_local = entry.kind == AppLauncherEntryKind::LocalApp;
    normalize_entry(AppLauncherEntry {
        name: picked.name.clone(),
        kind: picked.kind.clone(),
        target: picked.target.clone(),
        args: if local && was_local {
            entry.args.clone()
        } else {
            String::new()
        },
        stop_policy: if picked.kind == AppLauncherEntryKind::SteamApp {
            AppLauncherStopPolicy::KeepRunning
        } else {
            entry.stop_policy.clone()
        },
        run_as_administrator: local && was_local && entry.run_as_administrator,
        process_name: Some(picked.process_name.clone().unwrap_or_default()),
        working_directory: if local {
            picked.working_directory.clone()
        } else {
            None
        },
        ..entry.clone()
    })
}

/// An `AppLauncherRun`, the fields the dialog reads.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub entry_id: String,
    pub status: String,
    pub os_error_code: Option<i64>,
    pub error: Option<String>,
}

/// `activeRunForEntry`: the newest run of the entry in the active session.
pub fn active_run_for_entry<'a>(runs: &'a [Run], entry_id: &str) -> Option<&'a Run> {
    runs.iter().rev().find(|run| run.entry_id == entry_id)
}

/// `runErrorKey`.
pub fn run_error_key(run: &Run) -> Option<&'static str> {
    if run.status != "failed" {
        return None;
    }
    Some(match run.os_error_code {
        Some(740) => "dialog.app_launcher.run_error_elevation_required",
        Some(1223) => "dialog.app_launcher.run_error_elevation_cancelled",
        _ => "dialog.app_launcher.run_error_failed",
    })
}

/// A parsed `AppLauncherSnapshot`.
#[derive(Clone, Default)]
struct Snapshot {
    enabled: bool,
    entries: Vec<AppLauncherEntry>,
    runs: Vec<Run>,
}

impl Snapshot {
    fn parse(value: &Value) -> Self {
        Self {
            enabled: value
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            entries: value
                .get("entries")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|e| serde_json::from_value(e.clone()).ok())
                        .collect()
                })
                .unwrap_or_default(),
            runs: value
                .pointer("/activeSession/runs")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .map(|run| Run {
                            entry_id: run
                                .get("entryId")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            status: run
                                .get("status")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            os_error_code: run.get("osErrorCode").and_then(Value::as_i64),
                            error: run.get("error").and_then(Value::as_str).map(str::to_string),
                        })
                        .collect()
                })
                .unwrap_or_default(),
        }
    }
}

fn snapshot_value(snapshot: impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(snapshot).map_err(|e| e.to_string())
}

// --------------------------------------------------------------- The dialog

struct AppLauncherDialog {
    session: Entity<Session>,
    snapshot: Option<Snapshot>,
    loading: bool,
    saving: bool,
    editing: Option<AppLauncherEntry>,
    name: Entity<InputState>,
    args: Entity<InputState>,
    delay: Entity<InputState>,
    /// The entry whose values the three fields show.
    fields_for: String,
    _subscriptions: Vec<Subscription>,
    poll_generation: u64,
}

fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    width(1180., viewport)
}

/// Opens the dialog.
pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let name = input_state("", "", window, cx);
    let args = input_state("", "", window, cx);
    let delay = input_state("", "0", window, cx);
    let dialog = cx.new(|cx| {
        let mut subscriptions = Vec::new();
        // `onBlur` / Enter commit the typed name and args; the number field
        // commits each change.
        for (field, kind) in [(&name, 0u8), (&args, 1)] {
            subscriptions.push(cx.subscribe_in(
                field,
                window,
                move |d: &mut AppLauncherDialog, input, event: &InputEvent, window, cx| match event
                {
                    InputEvent::Change => {
                        let value = input.read(cx).value().to_string();
                        if let Some(entry) = d.editing.as_mut() {
                            if kind == 0 {
                                entry.name = value;
                            } else {
                                entry.args = value;
                            }
                        }
                        cx.notify();
                    }
                    InputEvent::Blur => d.commit_current(window, cx),
                    InputEvent::PressEnter { .. } if !input.read(cx).is_composing() => {
                        d.commit_current(window, cx)
                    }
                    _ => {}
                },
            ));
        }
        subscriptions.push(cx.subscribe_in(
            &delay,
            window,
            |d: &mut AppLauncherDialog, input, event: &InputEvent, window, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let Ok(value) = input.read(cx).value().trim().parse::<f64>() else {
                    return;
                };
                let seconds = normalize_launch_delay_seconds(value);
                if let Some(mut entry) = d.editing.clone() {
                    if entry.launch_delay_seconds != seconds {
                        entry.launch_delay_seconds = seconds;
                        d.commit(entry, window, cx);
                    }
                }
            },
        ));
        AppLauncherDialog {
            session: session.clone(),
            snapshot: None,
            loading: false,
            saving: false,
            editing: None,
            name: name.clone(),
            args: args.clone(),
            delay: delay.clone(),
            fields_for: String::new(),
            _subscriptions: subscriptions,
            poll_generation: 0,
        }
    });
    let closing = dialog.clone();
    let mut spec = host::DialogSpec::popover(dialog_width);
    spec.on_close = Some(Box::new(move |_, cx| {
        closing.update(cx, |d, _| d.poll_generation += 1);
    }));
    host::open(DIALOG, dialog.clone(), spec, window, cx);
    dialog.update(cx, |d, cx| d.load(window, cx));
}

impl AppLauncherDialog {
    fn entries(&self) -> &[AppLauncherEntry] {
        self.snapshot
            .as_ref()
            .map(|s| s.entries.as_slice())
            .unwrap_or(&[])
    }

    fn runs(&self) -> &[Run] {
        self.snapshot
            .as_ref()
            .map(|s| s.runs.as_slice())
            .unwrap_or(&[])
    }

    /// The first read, then a read every two seconds.
    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.loading = true;
        self.poll_generation += 1;
        let generation = self.poll_generation;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let mut first = true;
            loop {
                let value = backend
                    .call(|h| snapshot_value(h.app_launcher_snapshot()))
                    .await
                    .unwrap_or_else(|| Err("runtime stopped".into()));
                let Ok(keep) = this.update_in(cx, |d, window, cx| {
                    if d.poll_generation != generation {
                        return false;
                    }
                    match value {
                        Ok(value) => {
                            let next = Snapshot::parse(&value);
                            if first && d.editing.is_none() {
                                if let Some(entry) = next.entries.first() {
                                    d.select(entry.clone(), window, cx);
                                }
                            }
                            d.snapshot = Some(next);
                            d.fix_selection(window, cx);
                        }
                        Err(error) if first => {
                            let fallback = t("dialog.app_launcher.toast.load_failed", cx);
                            toast(ToastKind::Error, user_facing_error(&error, &fallback), cx);
                        }
                        Err(_) => {}
                    }
                    d.loading = false;
                    cx.notify();
                    true
                }) else {
                    break;
                };
                if !keep {
                    break;
                }
                first = false;
                cx.background_executor().timer(POLL).await;
            }
        })
        .detach();
    }

    /// The effect that moves the selection to the first entry when the
    /// selected one is gone.
    fn fix_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.as_ref() else {
            return;
        };
        let gone = !self.entries().iter().any(|e| e.id == editing.id);
        if gone {
            match self.entries().first().cloned() {
                Some(entry) => self.select(entry, window, cx),
                None => self.editing = None,
            }
        }
    }

    /// `setEditing({ ...entry, args: entry.args ?? '' })`, with the fields
    /// showing its values.
    fn select(&mut self, entry: AppLauncherEntry, window: &mut Window, cx: &mut Context<Self>) {
        // A draft that could not be saved (an emptied name) is dropped for the
        // saved entry, so the fields have to show it again.
        let unsaved = self
            .editing
            .as_ref()
            .is_some_and(|e| e.id == entry.id && normalize_entry(e.clone()).name.is_empty());
        if self.fields_for != entry.id || unsaved {
            self.fields_for = entry.id.clone();
            let (name, args, delay) = (
                entry.name.clone(),
                entry.args.clone(),
                entry.launch_delay_seconds.to_string(),
            );
            self.name.update(cx, |s, cx| s.set_value(name, window, cx));
            self.args.update(cx, |s, cx| s.set_value(args, window, cx));
            self.delay
                .update(cx, |s, cx| s.set_value(delay, window, cx));
        }
        self.editing = Some(entry);
        cx.notify();
    }

    /// Runs a save call and applies the snapshot it returns.
    fn save_with(
        &mut self,
        call: impl FnOnce(&Host) -> Result<Value, String> + Send + 'static,
        then: impl FnOnce(&mut Self, Option<Snapshot>, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.saving = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = backend
                .call(call)
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update_in(cx, |d, window, cx| {
                d.saving = false;
                let snapshot = match result {
                    Ok(value) => {
                        revisions::bump(Topic::ToolsStatus, cx);
                        Some(Snapshot::parse(&value))
                    }
                    Err(error) => {
                        let fallback = t("dialog.app_launcher.toast.save_failed", cx);
                        toast(ToastKind::Error, user_facing_error(&error, &fallback), cx);
                        None
                    }
                };
                if let Some(next) = &snapshot {
                    d.snapshot = Some(next.clone());
                }
                then(d, snapshot, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// `saveEntries`.
    fn save_entries(
        &mut self,
        entries: Vec<AppLauncherEntry>,
        then: impl FnOnce(&mut Self, Option<Snapshot>, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_with(
            move |h| {
                let snapshot = h
                    .set_app_launcher_entries(entries)
                    .map_err(|e| e.to_string())?;
                snapshot_value(snapshot)
            },
            then,
            window,
            cx,
        );
    }

    /// `commitEntry`.
    fn commit(&mut self, draft: AppLauncherEntry, window: &mut Window, cx: &mut Context<Self>) {
        let normalized = normalize_entry(draft.clone());
        if normalized.name.is_empty() || normalized.target.is_empty() {
            self.editing = Some(draft);
            cx.notify();
            return;
        }
        let saved = self
            .entries()
            .iter()
            .find(|e| e.id == normalized.id)
            .cloned();
        if saved.as_ref() == Some(&normalized) {
            self.editing = saved;
            cx.notify();
            return;
        }
        let entries: Vec<AppLauncherEntry> = self
            .entries()
            .iter()
            .map(|e| {
                if e.id == normalized.id {
                    normalized.clone()
                } else {
                    e.clone()
                }
            })
            .collect();
        let id = normalized.id.clone();
        self.save_entries(
            entries,
            move |d, next, _, _| {
                let Some(next) = next else { return };
                let saved = next
                    .entries
                    .iter()
                    .find(|e| e.id == id)
                    .cloned()
                    .unwrap_or(normalized);
                if d.editing.as_ref().is_some_and(|e| e.id == id) {
                    d.editing = Some(saved);
                }
            },
            window,
            cx,
        );
    }

    /// `onCommit(entry)` for the typed name and args.
    fn commit_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(entry) = self.editing.clone() {
            self.commit(entry, window, cx);
        }
    }

    /// `updateEnabled`.
    fn update_enabled(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.save_with(
            move |h| {
                let snapshot = h
                    .set_app_launcher_enabled(enabled)
                    .map_err(|e| e.to_string())?;
                snapshot_value(snapshot)
            },
            |_, _, _, _| {},
            window,
            cx,
        );
    }

    /// `toggleEntryEnabled`.
    fn toggle_entry(
        &mut self,
        id: &str,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editing) = self.editing.as_mut() {
            if editing.id == id {
                editing.enabled = enabled;
            }
        }
        let entries: Vec<AppLauncherEntry> = self
            .entries()
            .iter()
            .map(|e| {
                let mut e = e.clone();
                if e.id == id {
                    e.enabled = enabled;
                }
                e
            })
            .collect();
        self.save_entries(entries, |_, _, _, _| {}, window, cx);
    }

    /// `appAppLauncherTargetPick('auto')`: the file picker, then the entry
    /// fields from the picked file.
    fn pick_target(
        &mut self,
        done: impl FnOnce(&mut Self, AppLauncherPickedTarget, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.saving = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let path = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let picked = match path {
                Some(path) => {
                    let picked = picked_app_launcher_target(path);
                    if let Ok(target) = &picked {
                        if target.kind == AppLauncherEntryKind::LocalApp {
                            let file = target.target.clone();
                            let _ = backend
                                .call(move |h| h.register_host_file_access(file))
                                .await;
                        }
                    }
                    Some(picked)
                }
                None => None,
            };
            let _ = this.update_in(cx, |d, window, cx| {
                d.saving = false;
                match picked {
                    Some(Ok(picked)) => done(d, picked, window, cx),
                    Some(Err(error)) => {
                        let fallback = t("dialog.app_launcher.toast.pick_failed", cx);
                        toast(ToastKind::Error, user_facing_error(&error, &fallback), cx);
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `addApp`.
    fn add_app(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_target(
            |d, picked, window, cx| {
                let mut entry = default_entry(picked.kind.clone(), new_entry_id());
                entry.name = picked.name.clone();
                entry.target = picked.target.clone();
                entry.process_name = Some(picked.process_name.unwrap_or_default());
                let entry = normalize_entry(entry);
                let mut entries = d.entries().to_vec();
                entries.push(entry.clone());
                let id = entry.id.clone();
                d.save_entries(
                    entries,
                    move |d, next, window, cx| {
                        let Some(next) = next else { return };
                        let saved = next.entries.iter().find(|e| e.id == id).cloned();
                        d.select(saved.unwrap_or(entry), window, cx);
                    },
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    /// `browseEditingTarget`.
    fn browse_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.clone() else {
            return;
        };
        self.pick_target(
            move |d, picked, window, cx| {
                let next = apply_picked_target(&editing, &picked);
                // The fields show the picked name and args.
                d.fields_for.clear();
                d.select(next.clone(), window, cx);
                d.commit(next, window, cx);
            },
            window,
            cx,
        );
    }

    /// `removeEntry`.
    fn remove_entry(
        &mut self,
        entry: AppLauncherEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        let name = if entry.name.is_empty() {
            short_target(&entry)
        } else {
            entry.name.clone()
        };
        confirm(
            Confirm {
                details: String::new(),
                title: t("dialog.app_launcher.remove_app", cx).to_string(),
                description: t_with("dialog.app_launcher.remove_confirm", &[("name", name)], cx)
                    .to_string(),
                confirm_text: t("dialog.app_launcher.remove_app", cx).to_string(),
                cancel_text: t("confirm.cancel_button", cx).to_string(),
                destructive: true,
            },
            move |ok, window, cx| {
                if !ok {
                    return;
                }
                this.update(cx, |d, cx| {
                    let entries: Vec<AppLauncherEntry> = d
                        .entries()
                        .iter()
                        .filter(|e| e.id != entry.id)
                        .cloned()
                        .collect();
                    let id = entry.id.clone();
                    d.save_entries(
                        entries,
                        move |d, next, window, cx| {
                            let Some(next) = next else { return };
                            if d.editing.as_ref().is_some_and(|e| e.id == id) {
                                match next.entries.first().cloned() {
                                    Some(first) => d.select(first, window, cx),
                                    None => d.editing = None,
                                }
                            }
                        },
                        window,
                        cx,
                    );
                });
            },
            window,
            cx,
        );
    }
}

/// `createEntryId`.
fn new_entry_id() -> String {
    format!(
        "entry-{}-{:x}",
        crate::session::now_ms() as u64,
        std::process::id() ^ (crate::session::now_ms() as u64).rotate_left(13) as u32
    )
}

// -------------------------------------------------------------------- Views

impl AppLauncherDialog {
    fn table(&self, height: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let entries = self.entries().to_vec();
        let runs = self.runs();
        if entries.is_empty() {
            let this = cx.entity();
            let mut empty = Empty::new(if self.loading {
                t("dialog.app_launcher.loading", cx)
            } else {
                t("empty_state.app_launcher_title", cx)
            })
            .h(px(360.));
            if !self.loading {
                empty = empty
                    .icon("app-window")
                    .description(t("empty_state.app_launcher_description", cx));
                empty = empty.child(
                    Button::new(
                        "app-launcher-empty-add",
                        t("dialog.app_launcher.add_app", cx),
                    )
                    .variant(ButtonVariant::Link)
                    .on_click(move |_, window, cx| this.update(cx, |d, cx| d.add_app(window, cx)))
                    .into_any_element(),
                );
            }
            return div()
                .rounded(radius_lg())
                .border_1()
                .border_color(p.get("border"))
                .child(empty)
                .into_any_element();
        }

        let header_cell = |text_value: SharedString| {
            div()
                .px(px(8.))
                .text_size(px(text::SM))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("muted-foreground"))
                .child(text_value)
        };
        let header = div()
            .flex()
            .items_center()
            .h(px(40.))
            .border_b_1()
            .border_color(p.get("border"))
            .child(div().w(px(48.)).flex_none())
            .child(
                header_cell(t("dialog.app_launcher.name", cx))
                    .flex_1()
                    .min_w_0(),
            )
            .child(
                header_cell(t("dialog.app_launcher.scope", cx))
                    .w(px(96.))
                    .flex_none(),
            )
            .child(
                header_cell(t("dialog.app_launcher.target", cx))
                    .flex_1()
                    .min_w_0(),
            );

        let rows: Vec<AnyElement> = entries
            .iter()
            .map(|entry| {
                let selected = self.editing.as_ref().is_some_and(|e| e.id == entry.id);
                let run = active_run_for_entry(runs, &entry.id);
                let dim = !entry.enabled;
                let cell_color = if dim {
                    p.get("muted-foreground")
                } else {
                    p.get("foreground")
                };
                let (select_entry, toggle_id) = (entry.clone(), entry.id.clone());
                let (pick, toggle) = (cx.entity(), cx.entity());
                let mut name_cell = div().flex().flex_col().gap(px(2.)).min_w_0().child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(entry.name.clone()),
                );
                if let Some(run) = run {
                    name_cell = name_cell.child(
                        div()
                            .text_size(px(text::XS))
                            .text_color(if run.status == "failed" {
                                p.get("destructive")
                            } else {
                                p.get("muted-foreground")
                            })
                            .child(t(
                                &format!("dialog.app_launcher.run_status_{}", run.status),
                                cx,
                            )),
                    );
                }
                let hover = p.get("state-hover-surface");
                div()
                    .id(SharedString::from(format!("app-launcher-row-{}", entry.id)))
                    .flex()
                    .items_center()
                    .min_h(px(41.))
                    .border_b_1()
                    .border_color(p.get("border"))
                    .text_size(px(text::SM))
                    .cursor_pointer()
                    .when(selected, |el| el.bg(p.get("muted")))
                    .when(!selected, |el| el.hover(move |s| s.bg(hover)))
                    .on_click(move |_, window, cx| {
                        let entry = select_entry.clone();
                        pick.update(cx, |d, cx| d.select(entry, window, cx));
                    })
                    .child(
                        div().w(px(48.)).flex_none().px(px(8.)).child(
                            div()
                                .id(SharedString::from(format!(
                                    "app-launcher-toggle-cell-{}",
                                    entry.id
                                )))
                                .on_click(|_, _, cx| cx.stop_propagation())
                                .child(
                                    Switch::new(
                                        SharedString::from(format!(
                                            "app-launcher-enabled-{}",
                                            entry.id
                                        )),
                                        entry.enabled,
                                    )
                                    .size(SwitchSize::Sm)
                                    .disabled(self.saving)
                                    .on_change(
                                        move |enabled, window, cx| {
                                            let id = toggle_id.clone();
                                            toggle.update(cx, |d, cx| {
                                                d.toggle_entry(&id, enabled, window, cx)
                                            });
                                        },
                                    ),
                                ),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px(px(8.))
                            .text_color(cell_color)
                            .child(name_cell),
                    )
                    .child(
                        div()
                            .w(px(96.))
                            .flex_none()
                            .px(px(8.))
                            .text_color(cell_color)
                            .child(t(
                                &format!("dialog.app_launcher.scope_{}", scope_key(&entry.scope)),
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px(px(8.))
                            .truncate()
                            .font_family(MONO)
                            .text_size(px(text::XS))
                            .text_color(p.get("muted-foreground"))
                            .child(short_target(entry)),
                    )
                    .into_any_element()
            })
            .collect();

        div()
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("border"))
            .overflow_hidden()
            .child(header)
            .child(
                ScrollArea::new("app-launcher-table")
                    .max_h(px((height - 42.).max(120.)))
                    .child(div().flex().flex_col().children(rows)),
            )
            .into_any_element()
    }

    /// `EntryDetailsPanel`.
    fn details(&self, height: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let panel = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(360.))
            .min_h_0()
            .border_l_1()
            .border_color(p.get("border"))
            .pl(px(16.));
        let Some(entry) = self.editing.clone() else {
            return panel
                .child(
                    Empty::new(t("empty_state.app_launcher_selection_title", cx))
                        .icon("mouse-pointer-click")
                        .description(t("empty_state.app_launcher_selection_description", cx))
                        .h(px(320.)),
                )
                .into_any_element();
        };
        let run = active_run_for_entry(self.runs(), &entry.id).cloned();
        let saving = self.saving;
        let steam = entry.kind == AppLauncherEntryKind::SteamApp;
        let local = entry.kind == AppLauncherEntryKind::LocalApp;
        let stop_locked_key = if steam {
            Some("dialog.app_launcher.stop_locked_steam")
        } else if entry.run_as_administrator {
            Some("dialog.app_launcher.stop_locked_admin")
        } else {
            None
        };
        let name_missing = entry.name.trim().is_empty();

        let mut fields = div().flex().flex_col().gap(px(16.)).px(px(4.));
        if let Some((key, run)) = run_error_key_of(run.as_ref()) {
            let code = run.os_error_code.map(|c| c.to_string()).unwrap_or_default();
            let mut block = div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(field_error(t_with(key, &[("code", code)], cx), cx));
            if let Some(error) = run.error.as_ref().filter(|e| !e.is_empty()) {
                block = block.child(
                    div()
                        .font_family(MONO)
                        .text_size(px(text::XS))
                        .text_color(p.get("muted-foreground"))
                        .child(error.clone()),
                );
            }
            fields = fields.child(block);
        }
        // Name.
        let mut name_field = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(label(t("dialog.app_launcher.name", cx), cx))
            .child(
                TextInput::new(&self.name)
                    .disabled(saving)
                    .invalid(name_missing),
            );
        if name_missing {
            name_field =
                name_field.child(field_error(t("dialog.app_launcher.name_required", cx), cx));
        }
        fields = fields.child(name_field);
        // Target (read-only) with the picker.
        let browse = cx.entity();
        fields = fields.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(label(
                    if steam {
                        t("dialog.app_launcher.steam_app_id", cx)
                    } else {
                        t("dialog.app_launcher.target", cx)
                    },
                    cx,
                ))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h(px(32.))
                                .flex()
                                .items_center()
                                .px(px(10.))
                                .rounded(radius_lg())
                                .border_1()
                                .border_color(p.get("input"))
                                .font_family(MONO)
                                .text_size(px(text::XS))
                                .child(div().truncate().child(entry.target.clone())),
                        )
                        .child(hint_tooltip(
                            "app-launcher-browse-tip",
                            Button::new("app-launcher-browse", "")
                                .variant(ButtonVariant::Outline)
                                .size(ButtonSize::IconSm)
                                .icon("folder-open")
                                .disabled(saving)
                                .on_click(move |_, window, cx| {
                                    browse.update(cx, |d, cx| d.browse_target(window, cx))
                                }),
                            t("dialog.app_launcher.choose_target", cx),
                        )),
                ),
        );
        // Scope, run and stop policies.
        let scope_index = match entry.scope {
            AppLauncherScope::All => 0,
            AppLauncherScope::Desktop => 1,
            AppLauncherScope::Vr => 2,
        };
        let scope_entry = entry.clone();
        let this = cx.entity();
        fields = fields.child(toggle_field(
            "app-launcher-scope",
            t("dialog.app_launcher.scope", cx),
            ["all", "desktop", "vr"]
                .iter()
                .map(|v| t(&format!("dialog.app_launcher.scope_{v}"), cx))
                .collect(),
            scope_index,
            saving,
            None,
            move |index, window, cx| {
                let mut next = scope_entry.clone();
                next.scope = [
                    AppLauncherScope::All,
                    AppLauncherScope::Desktop,
                    AppLauncherScope::Vr,
                ][index];
                this.update(cx, |d, cx| d.commit(next, window, cx));
            },
            cx,
        ));
        let run_entry = entry.clone();
        let this = cx.entity();
        fields = fields.child(toggle_field(
            "app-launcher-run",
            t("dialog.app_launcher.run", cx),
            ["always", "skipIfRunning"]
                .iter()
                .map(|v| t(&format!("dialog.app_launcher.run_policy_short_{v}"), cx))
                .collect(),
            usize::from(entry.run_policy == AppLauncherRunPolicy::SkipIfRunning),
            saving,
            None,
            move |index, window, cx| {
                let mut next = run_entry.clone();
                next.run_policy = if index == 0 {
                    AppLauncherRunPolicy::Always
                } else {
                    AppLauncherRunPolicy::SkipIfRunning
                };
                this.update(cx, |d, cx| d.commit(next, window, cx));
            },
            cx,
        ));
        let stop_entry = entry.clone();
        let this = cx.entity();
        fields = fields.child(toggle_field(
            "app-launcher-stop",
            t("dialog.app_launcher.stop", cx),
            ["keepRunning", "closeByVrcx"]
                .iter()
                .map(|v| t(&format!("dialog.app_launcher.stop_policy_short_{v}"), cx))
                .collect(),
            if stop_locked_key.is_some() {
                0
            } else {
                usize::from(entry.stop_policy == AppLauncherStopPolicy::CloseByVrcx)
            },
            saving || stop_locked_key.is_some(),
            stop_locked_key.map(|k| t(k, cx)),
            move |index, window, cx| {
                let mut next = stop_entry.clone();
                next.stop_policy = if index == 0 {
                    AppLauncherStopPolicy::KeepRunning
                } else {
                    AppLauncherStopPolicy::CloseByVrcx
                };
                this.update(cx, |d, cx| d.commit(next, window, cx));
            },
            cx,
        ));
        // `run as administrator`: local apps on Windows only.
        if cfg!(windows) && local {
            let admin_entry = entry.clone();
            let this = cx.entity();
            fields = fields.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().child(label(
                                t("dialog.app_launcher.run_as_administrator", cx),
                                cx,
                            )))
                            .child(
                                Switch::new("app-launcher-admin", entry.run_as_administrator)
                                    .disabled(saving)
                                    .on_change(move |value, window, cx| {
                                        let mut next = admin_entry.clone();
                                        next.run_as_administrator = value;
                                        if value {
                                            next.stop_policy = AppLauncherStopPolicy::KeepRunning;
                                        }
                                        this.update(cx, |d, cx| d.commit(next, window, cx));
                                    }),
                            ),
                    )
                    .child(field_description(
                        t("dialog.app_launcher.run_as_administrator_description", cx),
                        cx,
                    )),
            );
        }
        // Launch delay.
        fields = fields.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(label(t("dialog.app_launcher.delay_seconds", cx), cx))
                .child(
                    NumberField::new("app-launcher-delay", &self.delay)
                        .min(0.)
                        .max(MAX_LAUNCH_DELAY_SECONDS)
                        .width(160.)
                        .disabled(saving),
                ),
        );
        if local {
            fields = fields.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(label(t("dialog.app_launcher.args", cx), cx))
                    .child(
                        TextInput::new(&self.args)
                            .disabled(saving)
                            .compact(32., text::XS, 16.),
                    ),
            );
        }
        let remove = cx.entity();
        let remove_entry = entry.clone();
        fields = fields.child(separator(cx)).child(
            div().flex().child(
                Button::new(
                    "app-launcher-remove",
                    t("dialog.app_launcher.remove_app", cx),
                )
                .variant(ButtonVariant::Destructive)
                .size(ButtonSize::Sm)
                .icon("trash-2")
                .disabled(saving)
                .on_click(move |_, window, cx| {
                    let entry = remove_entry.clone();
                    remove.update(cx, |d, cx| d.remove_entry(entry, window, cx));
                }),
            ),
        );

        panel
            .child(
                div()
                    .pb(px(12.))
                    .truncate()
                    .text_size(px(text::SM))
                    .font_weight(FontWeight::MEDIUM)
                    .child(if entry.name.is_empty() {
                        short_target(&entry)
                    } else {
                        entry.name
                    }),
            )
            .child(
                ScrollArea::new("app-launcher-details")
                    .max_h(px((height - 40.).max(160.)))
                    .child(fields),
            )
            .into_any_element()
    }
}

fn scope_key(scope: &AppLauncherScope) -> &'static str {
    match scope {
        AppLauncherScope::All => "all",
        AppLauncherScope::Desktop => "desktop",
        AppLauncherScope::Vr => "vr",
    }
}

fn run_error_key_of(run: Option<&Run>) -> Option<(&'static str, &Run)> {
    let run = run?;
    run_error_key(run).map(|key| (key, run))
}

/// `ToggleField`: a label over an outline toggle group of full width, with
/// an optional description.
#[allow(clippy::too_many_arguments)]
fn toggle_field(
    id: &'static str,
    title: SharedString,
    options: Vec<SharedString>,
    selected: usize,
    disabled: bool,
    description: Option<SharedString>,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let mut field = div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .when(disabled, |el| el.opacity(0.5))
        .child(label(title, cx));
    let count = options.len();
    let group = ToggleGroup::new(id, options)
        .variant(ToggleGroupVariant::Outline)
        .separators()
        .selected(Some(selected))
        .disabled_items(if disabled {
            vec![true; count]
        } else {
            Vec::new()
        })
        .on_select(move |index, window, cx| on_select(index, window, cx));
    field = field.child(div().w_full().child(group));
    if let Some(description) = description {
        field = field.child(field_description(description, cx));
    }
    field.into_any_element()
}

impl Render for AppLauncherDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        // `max-h-[85vh]` less the header, the dialog padding and the
        // switch row.
        let height = (css(viewport.height) * 0.85 - 120.).max(240.);
        let (enable, add) = (cx.entity(), cx.entity());
        let toolbar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        Switch::new(
                            "app-launcher-global",
                            self.snapshot.as_ref().is_some_and(|s| s.enabled),
                        )
                        .disabled(self.loading || self.saving)
                        .on_change(move |enabled, window, cx| {
                            enable.update(cx, |d, cx| d.update_enabled(enabled, window, cx))
                        }),
                    )
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .font_weight(FontWeight::MEDIUM)
                            .child(t("dialog.app_launcher.global_enabled", cx)),
                    ),
            )
            .child(
                div().flex_1().flex().justify_end().child(
                    Button::new("app-launcher-add", t("dialog.app_launcher.add_app", cx))
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .icon("plus")
                        .disabled(self.saving)
                        .on_click(move |_, window, cx| {
                            add.update(cx, |d, cx| d.add_app(window, cx))
                        }),
                ),
            );
        let table = self.table(height, cx);
        let details = self.details(height, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(dialog_header(t("dialog.app_launcher.header", cx), None, cx))
            .child(
                div()
                    .flex()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(12.))
                            .child(toolbar)
                            .child(table),
                    )
                    .child(details),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local() -> AppLauncherEntry {
        AppLauncherEntry {
            name: "  Tool ".into(),
            target: " C:/tool.exe ".into(),
            args: "--vr".into(),
            process_name: Some("  ".into()),
            working_directory: Some(" C:/ ".into()),
            run_as_administrator: true,
            stop_policy: AppLauncherStopPolicy::CloseByVrcx,
            ..default_entry(AppLauncherEntryKind::LocalApp, "a".into())
        }
    }

    #[test]
    fn entries_are_trimmed_and_admin_apps_keep_running() {
        let entry = normalize_entry(local());
        assert_eq!(entry.name, "Tool");
        assert_eq!(entry.target, "C:/tool.exe");
        assert_eq!(entry.args, "--vr");
        assert_eq!(entry.process_name, None);
        assert_eq!(entry.working_directory.as_deref(), Some("C:/"));
        assert!(entry.run_as_administrator);
        assert_eq!(entry.stop_policy, AppLauncherStopPolicy::KeepRunning);
    }

    #[test]
    fn steam_entries_have_no_args_admin_or_working_directory() {
        let entry = normalize_entry(AppLauncherEntry {
            kind: AppLauncherEntryKind::SteamApp,
            ..local()
        });
        assert_eq!(entry.args, "");
        assert!(!entry.run_as_administrator);
        assert_eq!(entry.working_directory, None);
        assert_eq!(entry.stop_policy, AppLauncherStopPolicy::KeepRunning);
        assert_eq!(short_target(&entry), "steam:C:/tool.exe");
    }

    #[test]
    fn the_launch_delay_is_a_whole_number_in_range() {
        assert_eq!(normalize_launch_delay_seconds(f64::NAN), 0);
        assert_eq!(normalize_launch_delay_seconds(-4.), 0);
        assert_eq!(normalize_launch_delay_seconds(2.9), 2);
        assert_eq!(normalize_launch_delay_seconds(1e12), u32::MAX);
    }

    #[test]
    fn a_picked_target_replaces_the_entry_and_keeps_local_settings() {
        let picked = AppLauncherPickedTarget {
            kind: AppLauncherEntryKind::LocalApp,
            name: "New".into(),
            target: "D:/new.exe".into(),
            process_name: Some("new".into()),
            working_directory: Some("D:/".into()),
        };
        let entry = apply_picked_target(&local(), &picked);
        assert_eq!(entry.name, "New");
        assert_eq!(entry.args, "--vr");
        assert!(entry.run_as_administrator);
        assert_eq!(entry.process_name.as_deref(), Some("new"));

        let steam = AppLauncherPickedTarget {
            kind: AppLauncherEntryKind::SteamApp,
            name: "Game".into(),
            target: "250820".into(),
            process_name: None,
            working_directory: None,
        };
        let entry = apply_picked_target(&local(), &steam);
        assert_eq!(entry.args, "");
        assert!(!entry.run_as_administrator);
        assert_eq!(entry.stop_policy, AppLauncherStopPolicy::KeepRunning);
    }

    fn run(entry: &str, status: &str, code: Option<i64>) -> Run {
        Run {
            entry_id: entry.into(),
            status: status.into(),
            os_error_code: code,
            error: None,
        }
    }

    #[test]
    fn the_newest_run_of_an_entry_is_shown() {
        let runs = [
            run("a", "failed", Some(740)),
            run("b", "running", None),
            run("a", "running", None),
        ];
        assert_eq!(active_run_for_entry(&runs, "a").unwrap().status, "running");
        assert!(active_run_for_entry(&runs, "c").is_none());
    }

    #[test]
    fn failed_runs_explain_the_windows_error() {
        assert_eq!(
            run_error_key(&run("a", "failed", Some(740))),
            Some("dialog.app_launcher.run_error_elevation_required")
        );
        assert_eq!(
            run_error_key(&run("a", "failed", Some(1223))),
            Some("dialog.app_launcher.run_error_elevation_cancelled")
        );
        assert_eq!(
            run_error_key(&run("a", "failed", None)),
            Some("dialog.app_launcher.run_error_failed")
        );
        assert_eq!(run_error_key(&run("a", "running", Some(740))), None);
    }

    #[test]
    fn the_snapshot_reads_entries_and_the_active_runs() {
        let value = serde_json::json!({
            "enabled": true,
            "entries": [{
                "id": "a", "enabled": true, "name": "N", "kind": "localApp",
                "scope": "vr", "target": "t", "launchDelaySeconds": 3,
                "runPolicy": "skipIfRunning", "stopPolicy": "closeByVrcx",
                "runAsAdministrator": false
            }],
            "activeSession": { "runs": [
                { "entryId": "a", "status": "failed", "osErrorCode": 740, "error": "x" }
            ]},
            "testRuns": []
        });
        let snapshot = Snapshot::parse(&value);
        assert!(snapshot.enabled);
        assert_eq!(snapshot.entries.len(), 1);
        assert_eq!(snapshot.entries[0].scope, AppLauncherScope::Vr);
        assert_eq!(snapshot.runs[0].os_error_code, Some(740));
    }
}
