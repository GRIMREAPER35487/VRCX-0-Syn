//! `ProfileBackupDialog.tsx` with `useProfileBackupSettings` and
//! `useProfileRestoreRollback`: the automatic backup settings, a manual
//! backup, restoring from a backup file and clearing retained rollback data.
//! The restore flow (`ProfileBackupDialogs.tsx`, `profileRestoreSelectionService`)
//! is a second dialog that opens once a backup file is picked.
//!
//! The `profileBackupStatus` status is read every second while the dialog is
//! open; the restore flow follows the session's `profileRestoreProgress`
//! slice (`applyRestoreProgress`) and shows its stage and percentage. The
//! result of a restore the previous run made is read at launch by
//! `dialogs::system::profile_restore_result`. Nothing here runs unless the
//! user presses its button.

use std::cell::Cell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, PathPromptOptions, SharedString,
    Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::Value;
use vrcx_0_native_kit::components::{
    icon, progress, separator, spinner_sized, Button, ButtonSize, ButtonVariant, Switch,
};
use vrcx_0_native_kit::dates::{format_date_time, DateOptions, FormatStyle};
use vrcx_0_native_kit::forms::{field_description, label, NumberField};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::input_state;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, theme};

use super::super::chrome::{width_3xl, width_lg};
use super::super::host;
use super::offline_record::confirm_disabling_backup_with_recorder;
use crate::backend::Backend;
use crate::entity::actions::toast;
use crate::entity::modal::{confirm, Confirm};
use crate::entity::text::date_prefs;
use crate::revisions::{self, Seen, Topic};
use crate::session::Session;

const DIALOG: &str = "tool-profile-backup";
const RESTORE_DIALOG: &str = "tool-profile-restore";
const BACKUP_EXTENSION: &str = "vrcx0backup";
const POLL: Duration = Duration::from_secs(1);

// ------------------------------------------------------------ Pure helpers

/// `PROFILE_BACKUP_ERROR_KEYS` / `profileBackupErrorKey`.
pub fn profile_backup_error_key(code: &str) -> &'static str {
    match code {
        "operationBusy" => "profile_backup.error.busy",
        "deliveryPending" => "profile_backup.error.delivery_pending",
        "pendingRestore" => "profile_backup.error.pending_restore",
        "pendingDataDirMigration" => "data_dir_migration.error.pendingMigration",
        "directoryUnavailable" => "profile_backup.error.directory_unavailable",
        "permissionDenied" => "profile_backup.error.permission_denied",
        "localDiskFull" => "profile_backup.error.local_disk_full",
        "targetDiskFull" => "profile_backup.error.target_disk_full",
        "deviceRemoved" => "profile_backup.error.device_removed",
        "alreadyExists" => "profile_backup.error.already_exists",
        "artifactMissing" => "profile_backup.error.backup_unavailable",
        "snapshotFailed" => "profile_backup.error.snapshot_failed",
        "packageFailed" => "profile_backup.error.package_failed",
        "io" => "profile_backup.error.io",
        _ => "profile_backup.error.unknown",
    }
}

/// `profileBackupPhaseKey`.
pub fn profile_backup_phase_key(
    kind: Option<&str>,
    phase: Option<&str>,
    percent: Option<u8>,
) -> &'static str {
    match (phase, percent) {
        (Some("deliver"), None) => "profile_backup.phase_finalize",
        (Some("snapshot"), _) => "profile_backup.phase_snapshot",
        (Some("package"), _) => "profile_backup.phase_package",
        (Some("deliver"), _) => "profile_backup.phase_deliver",
        _ if kind == Some("auto") => "profile_backup.automatic_running",
        _ => "profile_backup.manual_running",
    }
}

/// `PROFILE_RESTORE_VALIDATION_ERROR_KEYS` / `profileRestoreFailureKey`.
pub fn profile_restore_failure_key(code: &str) -> &'static str {
    match code {
        "operationBusy" => "profile_backup.error.busy",
        "pendingRestore" => "profile_backup.error.pending_restore",
        "pendingDataDirMigration" => "data_dir_migration.error.pendingMigration",
        "invalidArchive" | "invalidEntries" | "invalidAppVersion" => {
            "profile_backup.error.invalid_archive"
        }
        "unsupportedManifestVersion" => "profile_backup.error.unsupported_manifest",
        "newerAppVersion" => "profile_backup.error.newer_app_version",
        "newerDatabaseVersion" => "profile_backup.error.newer_database_version",
        "contentSizeMismatch" | "contentHashMismatch" => "profile_backup.error.checksum_mismatch",
        "validationExpired" => "profile_backup.error.validation_expired",
        "databaseCheckFailed" | "databaseVersionMismatch" => {
            "profile_backup.error.database_corrupt"
        }
        "notProfileDatabase" => "profile_backup.error.not_vrcx0_profile",
        "stagingCorrupted" => "profile_backup.restore_failure.staging_corrupted",
        "databaseOpenFailed" => "profile_backup.restore_failure.db_open_failed",
        "io" => "profile_backup.error.io",
        _ => "profile_backup.error.unknown",
    }
}

/// `profileRestoreRollbackErrorKey`.
pub fn profile_restore_rollback_error_key(code: &str) -> &'static str {
    match code {
        "operationBusy" => "profile_backup.rollback_error.busy",
        "pendingRestore" => "profile_backup.rollback_error.protected",
        "pendingDataDirMigration" => "data_dir_migration.error.pendingMigration",
        "io" => "profile_backup.rollback_error.io",
        _ => "profile_backup.error.unknown",
    }
}

/// `getStatusTitleKey`.
pub fn status_title_key(state: &str, kind: Option<&str>) -> &'static str {
    match state {
        "running" if kind == Some("auto") => "profile_backup.automatic_running",
        "running" => "profile_backup.manual_running",
        "retryable" => "profile_backup.retryable_title",
        "error" => "profile_backup.error_title",
        _ => "",
    }
}

/// `manualBackupDefaultFileName`.
pub fn manual_backup_default_file_name(now: chrono::NaiveDateTime) -> String {
    format!(
        "VRCX-0-backup-{}.{BACKUP_EXTENSION}",
        now.format("%Y%m%d-%H%M%S")
    )
}

/// `clampInteger`: an unreadable value is the minimum.
pub fn clamp_integer(value: &str, min: i64, max: i64) -> i64 {
    // `Number.parseInt`: the leading integer.
    let trimmed = value.trim_start();
    let end = trimmed
        .char_indices()
        .find(|(ix, c)| !(c.is_ascii_digit() || (*ix == 0 && (*c == '-' || *c == '+'))))
        .map_or(trimmed.len(), |(ix, _)| ix);
    trimmed[..end]
        .parse::<i64>()
        .map_or(min, |parsed| parsed.clamp(min, max))
}

/// `commitNumericDraft`: the text the field then shows and the change to
/// save, if any. While a save runs the stored value is about to change, so
/// the commit is always saved.
fn commit_numeric(
    interval: bool,
    draft: &str,
    settings: &Settings,
    saving: bool,
) -> (String, Option<Change>) {
    if interval {
        let days = clamp_integer(draft, 1, 30) as u8;
        let change =
            (saving || days != settings.interval_days).then_some(Change::IntervalDays(days));
        (days.to_string(), change)
    } else {
        let count = clamp_integer(draft, 2, 30) as u8;
        let extra = count - 1;
        let change =
            (saving || extra != settings.retain_extra).then_some(Change::RetainExtra(extra));
        (count.to_string(), change)
    }
}

/// `with_fixed_extension` of the shell's save dialog.
fn with_fixed_extension(mut path: PathBuf) -> PathBuf {
    if path.extension().and_then(|e| e.to_str()) != Some(BACKUP_EXTENSION) {
        path.set_extension(BACKUP_EXTENSION);
    }
    path
}

fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

// ------------------------------------------------------------------ State

#[derive(Clone, Debug, PartialEq)]
struct Settings {
    auto_enabled: bool,
    interval_days: u8,
    retain_extra: u8,
    target_dir: String,
    last_auto_at: Option<String>,
}

impl Settings {
    fn parse(value: &Value) -> Option<Self> {
        Some(Self {
            auto_enabled: value.get("autoEnabled")?.as_bool()?,
            interval_days: value.get("autoIntervalDays")?.as_u64()? as u8,
            retain_extra: value.get("autoRetainExtra")?.as_u64()? as u8,
            target_dir: value.get("autoTargetDir")?.as_str()?.to_string(),
            last_auto_at: string(value, "lastAutoAt"),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Outcome {
    revision: u64,
    kind: String,
    succeeded: bool,
    file_name: Option<String>,
    error_code: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Status {
    state: String,
    kind: Option<String>,
    phase: Option<String>,
    percent: Option<u8>,
    error_code: Option<String>,
    error_path: Option<String>,
    outcome: Option<Outcome>,
}

fn string(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_string)
}

impl Status {
    fn parse(value: &Value) -> Self {
        let error = value.get("error").filter(|e| !e.is_null());
        Self {
            state: string(value, "state").unwrap_or_else(|| "idle".into()),
            kind: string(value, "kind"),
            phase: string(value, "phase"),
            percent: value
                .get("percent")
                .and_then(Value::as_u64)
                .map(|p| p as u8),
            error_code: error.and_then(|e| string(e, "code")),
            error_path: error.and_then(|e| string(e, "path")),
            outcome: value
                .get("lastOutcome")
                .filter(|o| !o.is_null())
                .map(|o| Outcome {
                    revision: o.get("revision").and_then(Value::as_u64).unwrap_or(0),
                    kind: string(o, "kind").unwrap_or_default(),
                    succeeded: o.get("succeeded").and_then(Value::as_bool).unwrap_or(false),
                    file_name: string(o, "fileName"),
                    error_code: string(o, "errorCode"),
                }),
        }
    }

    fn running(&self) -> bool {
        self.state == "running"
    }
}

/// What the backend gave back for an action that can be refused.
struct ActionOutcome {
    accepted: bool,
    status: Value,
    error_code: Option<String>,
}

impl ActionOutcome {
    fn parse(value: &Value) -> Self {
        Self {
            accepted: value
                .get("accepted")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            status: value.get("status").cloned().unwrap_or(Value::Null),
            error_code: value
                .get("error")
                .filter(|e| !e.is_null())
                .and_then(|e| string(e, "code")),
        }
    }

    fn error_key(&self) -> &'static str {
        profile_backup_error_key(self.error_code.as_deref().unwrap_or(""))
    }
}

/// What a settings change does.
#[derive(Debug, PartialEq)]
enum Change {
    AutoEnabled(bool),
    EnableWithFolder(String),
    TargetDir(String),
    IntervalDays(u8),
    RetainExtra(u8),
}

pub struct ProfileBackupDialog {
    session: Entity<Session>,
    settings: Option<Settings>,
    loading: bool,
    saving: bool,
    starting_manual: bool,
    selecting_restore: bool,
    toggling_auto: bool,
    status: Status,
    action_running: bool,
    /// `(count, cleanupAllowed)`.
    rollback: Option<(u32, bool)>,
    /// The restore toast can clear the rollback data under this dialog.
    rollback_seen: Seen,
    cleanup_running: bool,
    interval: Entity<InputState>,
    keep: Entity<InputState>,
    /// The interval and keep fields hold an edit that is not committed.
    dirty: [bool; 2],
    /// Changes made while a save ran, saved after it in order.
    queued: VecDeque<Change>,
    /// Bumped when the dialog closes, which stops its tasks.
    generation: u64,
    notified_revision: u64,
    _subscriptions: Vec<Subscription>,
}

pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let interval = input_state("", "7", window, cx);
    let keep = input_state("", "3", window, cx);
    let dialog = cx.new(|cx| {
        let mut subscriptions = Vec::new();
        for (field, is_interval) in [(&interval, true), (&keep, false)] {
            subscriptions.push(cx.subscribe_in(
                field,
                window,
                // The web commits on blur, Enter and the stepper (the field
                // raises `Blur` for a stepper click).
                move |d: &mut ProfileBackupDialog, _, event: &InputEvent, window, cx| {
                    let ix = usize::from(!is_interval);
                    match event {
                        InputEvent::Change => d.dirty[ix] = true,
                        InputEvent::Blur | InputEvent::PressEnter { .. } if d.dirty[ix] => {
                            d.commit_number(is_interval, window, cx);
                        }
                        _ => {}
                    }
                },
            ));
        }
        ProfileBackupDialog {
            session: session.clone(),
            settings: None,
            loading: true,
            saving: false,
            starting_manual: false,
            selecting_restore: false,
            toggling_auto: false,
            status: Status::default(),
            action_running: false,
            rollback: None,
            rollback_seen: Seen::new(Topic::ToolsStatus),
            cleanup_running: false,
            interval: interval.clone(),
            keep: keep.clone(),
            dirty: [false; 2],
            queued: VecDeque::new(),
            generation: 0,
            notified_revision: 0,
            _subscriptions: subscriptions,
        }
    });
    let closing = dialog.clone();
    let mut spec = host::DialogSpec::popover(width_3xl);
    spec.on_close = Some(Box::new(move |window, cx| {
        closing.update(cx, |d, cx| {
            // An edit still in a field is saved.
            for (ix, interval) in [(0, true), (1, false)] {
                if d.dirty[ix] {
                    d.commit_number(interval, window, cx);
                }
            }
            d.generation += 1;
        });
    }));
    host::open(DIALOG, dialog.clone(), spec, window, cx);
    dialog.update(cx, |d, cx| d.load(window, cx));
}

/// The newest outcome revision that was toasted.
static ANNOUNCED: AtomicU64 = AtomicU64::new(0);

/// Whether `revision` is newer than every one claimed so far.
fn claim(announced: &AtomicU64, revision: u64) -> bool {
    announced.fetch_max(revision, Ordering::AcqRel) < revision
}

/// The outcome toast of `ProfileBackupDialogs`, once per outcome.
fn announce(outcome: &Outcome, cx: &mut App) {
    if !claim(&ANNOUNCED, outcome.revision) {
        return;
    }
    if outcome.succeeded {
        let title = t("profile_backup.backup_saved", cx);
        toast(ToastKind::Success, title, cx);
    } else {
        let key = profile_backup_error_key(outcome.error_code.as_deref().unwrap_or(""));
        toast(ToastKind::Error, t(key, cx), cx);
    }
}

/// For the session to call on every `profileBackupStatus` event, so a backup
/// that ends with the dialog closed is announced too.
pub(crate) fn on_status_event(payload: &Value, cx: &mut App) {
    if let Some(outcome) = Status::parse(payload).outcome {
        announce(&outcome, cx);
    }
}

fn status_value(h: &crate::settings::advanced_ops::Host) -> Value {
    serde_json::to_value(h.profile_backup().current_status()).unwrap_or(Value::Null)
}

impl ProfileBackupDialog {
    /// The settings, the status and the rollback state, then the poll.
    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.generation += 1;
        let generation = self.generation;
        cx.spawn_in(window, async move |this, cx| {
            let loaded = backend
                .call(|h| {
                    let runtime = h.profile_backup();
                    (
                        serde_json::to_value(runtime.settings()).unwrap_or(Value::Null),
                        status_value(h),
                        runtime
                            .restore_rollback_state()
                            .ok()
                            .and_then(|s| serde_json::to_value(s).ok()),
                    )
                })
                .await;
            let Ok(()) = this.update_in(cx, |d, window, cx| {
                if d.generation != generation {
                    return;
                }
                d.loading = false;
                match loaded {
                    Some((settings, status, rollback)) => {
                        d.settings = Settings::parse(&settings);
                        d.sync_fields(window, cx);
                        d.status = Status::parse(&status);
                        // Outcomes from before the dialog opened are old news.
                        d.notified_revision = d.status.outcome.as_ref().map_or(0, |o| o.revision);
                        d.rollback = rollback.as_ref().map(rollback_of);
                    }
                    None => {
                        let title = t("profile_backup.settings_load_failed", cx);
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            }) else {
                return;
            };
            loop {
                cx.background_executor().timer(POLL).await;
                let status = backend.call(status_value).await;
                let Ok(keep) = this.update_in(cx, |d, window, cx| {
                    if d.generation != generation {
                        return false;
                    }
                    if let Some(status) = status {
                        d.apply_status(&status, window, cx);
                    }
                    true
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

    /// The rollback state alone, without restarting the poll.
    fn refresh_rollback(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let state = backend
                .call(|h| {
                    h.profile_backup()
                        .restore_rollback_state()
                        .ok()
                        .and_then(|s| serde_json::to_value(s).ok())
                })
                .await
                .flatten();
            let _ = this.update(cx, |d, cx| {
                if d.generation != generation {
                    return;
                }
                if let Some(state) = state {
                    d.rollback = Some(rollback_of(&state));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `applyStatus`, the outcome toasts of `ProfileBackupDialogs` and the
    /// settings read again after an automatic backup.
    fn apply_status(&mut self, value: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let next = Status::parse(value);
        if next == self.status {
            return;
        }
        if let Some(outcome) = next.outcome.clone() {
            if outcome.revision > self.notified_revision {
                self.notified_revision = outcome.revision;
                announce(&outcome, cx);
                if outcome.succeeded && outcome.kind == "auto" {
                    self.reload_settings(window, cx);
                }
            }
        }
        self.status = next;
        cx.notify();
    }

    fn reload_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let settings = backend
                .call(|h| serde_json::to_value(h.profile_backup().settings()).ok())
                .await
                .flatten();
            let _ = this.update_in(cx, |d, window, cx| {
                if let Some(settings) = settings.as_ref().and_then(Settings::parse) {
                    d.settings = Some(settings);
                    d.sync_fields(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The number fields show the saved values (`numericDraftValue`), but
    /// for one still being edited.
    fn sync_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.clone() else {
            return;
        };
        if self.saving {
            return;
        }
        let interval = settings.interval_days.to_string();
        let keep = (u32::from(settings.retain_extra) + 1).to_string();
        for (ix, field, text) in [(0, &self.interval, interval), (1, &self.keep, keep)] {
            if !self.dirty[ix] {
                field.update(cx, |s, cx| s.set_value(text, window, cx));
            }
        }
    }

    fn disabled(&self) -> bool {
        self.loading || self.saving || self.settings.is_none() || self.status.running()
    }

    /// `commitNumericDraft`.
    fn commit_number(&mut self, interval: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.clone() else {
            return;
        };
        self.dirty[usize::from(!interval)] = false;
        let field = if interval { &self.interval } else { &self.keep };
        let draft = field.read(cx).value().to_string();
        let (text, change) = commit_numeric(interval, &draft, &settings, self.saving);
        if text != draft {
            field.update(cx, |s, cx| s.set_value(text, window, cx));
        }
        if let Some(change) = change {
            self.persist(change, window, cx);
        }
    }

    /// `persistSettings`: the new settings are shown while saving and put
    /// back when saving fails.
    fn persist(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            self.queued.push_back(change);
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let previous = self.settings.clone();
        self.saving = true;
        cx.notify();
        // Held, so a save and those queued behind it finish after a close.
        let dialog = cx.entity();
        cx.spawn_in(window, async move |this, cx| {
            let result = backend
                .call(move |h| {
                    let runtime = h.profile_backup();
                    let mut settings = runtime.settings();
                    match change {
                        Change::AutoEnabled(enabled) => settings.auto_enabled = enabled,
                        Change::EnableWithFolder(dir) => {
                            settings.auto_target_dir = dir;
                            settings.auto_enabled = true;
                        }
                        Change::TargetDir(dir) => settings.auto_target_dir = dir,
                        Change::IntervalDays(days) => settings.auto_interval_days = days,
                        Change::RetainExtra(extra) => settings.auto_retain_extra = extra,
                    }
                    runtime
                        .set_settings(settings)
                        .map(|saved| serde_json::to_value(saved).unwrap_or(Value::Null))
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update_in(cx, |d, window, cx| {
                d.saving = false;
                match result {
                    Some(Ok(saved)) => {
                        d.settings = Settings::parse(&saved).or(previous);
                        revisions::bump(Topic::ToolsStatus, cx);
                    }
                    _ => {
                        d.settings = previous;
                        let title = t("profile_backup.settings_save_failed", cx);
                        toast(ToastKind::Error, title, cx);
                    }
                }
                match d.queued.pop_front() {
                    Some(next) => d.persist(next, window, cx),
                    None => d.sync_fields(window, cx),
                }
                cx.notify();
            });
            drop(dialog);
        })
        .detach();
    }

    /// `selectBackupFolder`: the picked folder, registered for writing.
    async fn grant_folder(backend: &Backend, picked: Option<PathBuf>) -> Option<String> {
        let picked = picked?;
        let grant = picked.clone();
        let _ = backend
            .call(move |h| h.register_host_file_access(grant))
            .await;
        Some(picked.to_string_lossy().into_owned())
    }

    /// `setAutoEnabled`.
    fn set_auto_enabled(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.clone() else {
            return;
        };
        if self.saving || enabled == settings.auto_enabled || self.toggling_auto {
            return;
        }
        if !enabled {
            // `confirmDisablingBackupWithRecorder`, then the save.
            let Some(backend) = self.session.read(cx).backend.clone() else {
                return;
            };
            self.toggling_auto = true;
            cx.notify();
            let handle = window.window_handle();
            cx.spawn(async move |this, cx| {
                let confirmed = confirm_disabling_backup_with_recorder(&backend, handle, cx).await;
                let _ = cx.update_window(handle, |_, window, cx| {
                    this.update(cx, |d, cx| {
                        d.toggling_auto = false;
                        if confirmed {
                            d.persist(Change::AutoEnabled(false), window, cx);
                        }
                        cx.notify();
                    })
                });
            })
            .detach();
            return;
        }
        if !settings.target_dir.is_empty() {
            self.persist(Change::AutoEnabled(true), window, cx);
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let receiver = cx.prompt_for_paths(folder_options());
        self.toggling_auto = true;
        cx.spawn_in(window, async move |this, cx| {
            // `selectBackupFolder`: a picker that fails toasts and picks nothing.
            let picked = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => None,
                _ => {
                    let _ = cx.update(|_, cx| {
                        let title = t("profile_backup.folder_selection_failed", cx);
                        toast(ToastKind::Error, title, cx);
                    });
                    None
                }
            };
            let folder = Self::grant_folder(&backend, picked).await;
            let _ = this.update_in(cx, |d, window, cx| {
                d.toggling_auto = false;
                if let Some(dir) = folder {
                    d.persist(Change::EnableWithFolder(dir), window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `chooseAutomaticBackupFolder`.
    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_none() || self.saving {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let receiver = cx.prompt_for_paths(folder_options());
        cx.spawn_in(window, async move |this, cx| {
            // `selectBackupFolder`: a picker that fails toasts and picks nothing.
            let picked = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => None,
                _ => {
                    let _ = cx.update(|_, cx| {
                        let title = t("profile_backup.folder_selection_failed", cx);
                        toast(ToastKind::Error, title, cx);
                    });
                    None
                }
            };
            let folder = Self::grant_folder(&backend, picked).await;
            let _ = this.update_in(cx, |d, window, cx| {
                if let Some(dir) = folder {
                    d.persist(Change::TargetDir(dir), window, cx);
                }
            });
        })
        .detach();
    }

    /// `startManualBackup`.
    fn start_manual_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.clone() else {
            return;
        };
        if self.starting_manual {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let directory = if settings.target_dir.is_empty() {
            home_dir()
        } else {
            PathBuf::from(&settings.target_dir)
        };
        let name = manual_backup_default_file_name(chrono::Local::now().naive_local());
        let receiver = cx.prompt_for_new_path(&directory, Some(&name));
        self.starting_manual = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let target = match receiver.await {
                Ok(Ok(Some(path))) => Some(with_fixed_extension(path)),
                _ => None,
            };
            let outcome = match target {
                Some(path) => {
                    let grant = path.clone();
                    let _ = backend
                        .call(move |h| h.register_host_file_access(grant))
                        .await;
                    let target = path.to_string_lossy().into_owned();
                    Some(
                        backend
                            .call(move |h| {
                                h.profile_backup()
                                    .run_manual(target)
                                    .map(|o| serde_json::to_value(o).unwrap_or(Value::Null))
                                    .map_err(|e| e.to_string())
                            })
                            .await,
                    )
                }
                None => None,
            };
            let _ = this.update_in(cx, |d, window, cx| {
                d.starting_manual = false;
                match outcome {
                    Some(Some(Ok(value))) => {
                        let outcome = ActionOutcome::parse(&value);
                        d.apply_status(&outcome.status, window, cx);
                        if !outcome.accepted {
                            toast(ToastKind::Error, t(outcome.error_key(), cx), cx);
                        }
                    }
                    Some(_) => {
                        let title = t("profile_backup.backup_start_failed", cx);
                        toast(ToastKind::Error, title, cx);
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `runStatusAction`.
    fn status_action(&mut self, action: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.action_running = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = backend
                .call(move |h| {
                    let runtime = h.profile_backup();
                    let value = match action {
                        "retry" => serde_json::to_value(runtime.retry_delivery()),
                        "discard" => serde_json::to_value(runtime.discard_pending()),
                        _ => serde_json::to_value(runtime.dismiss_error()).map(
                            |status| serde_json::json!({ "accepted": true, "status": status }),
                        ),
                    };
                    value.unwrap_or(Value::Null)
                })
                .await;
            let _ = this.update_in(cx, |d, window, cx| {
                d.action_running = false;
                match result {
                    Some(value) => {
                        let outcome = ActionOutcome::parse(&value);
                        d.apply_status(&outcome.status, window, cx);
                        if !outcome.accepted {
                            toast(ToastKind::Error, t(outcome.error_key(), cx), cx);
                        }
                    }
                    None => {
                        let title = t("profile_backup.action_failed", cx);
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `selectProfileBackupToRestore`: picks a backup and opens the restore
    /// dialog, which validates it.
    fn select_backup_to_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selecting_restore {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let session = self.session.clone();
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        self.selecting_restore = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let picked = match receiver.await {
                Ok(Ok(Some(paths))) => Some(paths.into_iter().next()),
                Ok(Ok(None)) => None,
                _ => Some(None),
            };
            let path = match picked {
                Some(Some(path)) => {
                    let grant = path.clone();
                    let _ = backend
                        .call(move |h| h.register_host_file_access(grant))
                        .await;
                    Some(path)
                }
                Some(None) => {
                    let _ = this.update_in(cx, |_, _, cx| {
                        let title = t("profile_backup.file_selection_failed", cx);
                        toast(ToastKind::Error, title, cx);
                    });
                    None
                }
                None => None,
            };
            let _ = this.update_in(cx, |d, window, cx| {
                d.selecting_restore = false;
                if let Some(path) = path {
                    open_restore_flow(&session, path, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `confirmAndClearRollback`.
    fn clear_rollback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cleanup_running {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.cleanup_running = true;
        cx.notify();
        let this = cx.entity();
        confirm(
            rollback_confirm(cx),
            move |ok, window, cx| {
                if !ok {
                    this.update(cx, |d, cx| {
                        d.cleanup_running = false;
                        cx.notify();
                    });
                    return;
                }
                this.update(cx, |d, cx| d.run_clear_rollback(backend, window, cx));
            },
            window,
            cx,
        );
    }

    fn run_clear_rollback(
        &mut self,
        backend: Backend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let outcome = backend
                .call(|h| {
                    serde_json::to_value(h.profile_backup().clear_restore_rollback())
                        .unwrap_or(Value::Null)
                })
                .await;
            let _ = this.update_in(cx, |d, _, cx| {
                d.cleanup_running = false;
                match outcome {
                    Some(value) => {
                        if let Some(state) = value.get("state") {
                            d.rollback = Some(rollback_of(state));
                        }
                        if rollback_accepted(&value) {
                            revisions::bump(Topic::ToolsStatus, cx);
                            d.rollback_seen.mark();
                            dismiss_rollback_toast(cx);
                            let title = t("profile_backup.rollback_cleanup_succeeded", cx);
                            toast(ToastKind::Success, title, cx);
                        } else {
                            toast(ToastKind::Error, t(rollback_failure_key(&value), cx), cx);
                        }
                    }
                    None => {
                        let title = t("profile_backup.rollback_error.io", cx);
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// `PROFILE_RESTORE_ROLLBACK_TOAST_ID`.
pub const PROFILE_RESTORE_ROLLBACK_TOAST_ID: &str = "profile-restore-rollback-retained";

/// `toast.close(PROFILE_RESTORE_ROLLBACK_TOAST_ID)`.
fn dismiss_rollback_toast(cx: &mut App) {
    let toaster = cx
        .try_global::<crate::entity::actions::EntityActions>()
        .and_then(|actions| actions.toaster.clone());
    if let Some(toaster) = toaster {
        toaster.update(cx, |toaster, cx| {
            toaster.dismiss_key(PROFILE_RESTORE_ROLLBACK_TOAST_ID, cx)
        });
    }
}

/// `confirmAndClearRollback` for a caller without the dialog (the startup
/// restore result's toast): the confirm, then the cleanup, its toast, and
/// the retained-rollback toast closed on success.
pub fn confirm_and_clear_rollback(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    confirm(
        rollback_confirm(cx),
        move |ok, _, cx| {
            if !ok {
                return;
            }
            cx.spawn(async move |cx| {
                let outcome = backend
                    .call(|h| {
                        serde_json::to_value(h.profile_backup().clear_restore_rollback())
                            .unwrap_or(Value::Null)
                    })
                    .await;
                cx.update(|cx| {
                    if outcome.as_ref().is_some_and(rollback_accepted) {
                        revisions::bump(Topic::ToolsStatus, cx);
                        dismiss_rollback_toast(cx);
                        let title = t("profile_backup.rollback_cleanup_succeeded", cx);
                        toast(ToastKind::Success, title, cx);
                        return;
                    }
                    let key = outcome
                        .as_ref()
                        .map_or("profile_backup.rollback_error.io", rollback_failure_key);
                    toast(ToastKind::Error, t(key, cx), cx);
                });
            })
            .detach();
        },
        window,
        cx,
    );
}

/// The confirmation shared by both `confirmAndClearRollback` entry points.
fn rollback_confirm(cx: &App) -> Confirm {
    Confirm {
        details: String::new(),
        title: t("profile_backup.rollback_cleanup_confirm_title", cx).to_string(),
        description: t("profile_backup.rollback_cleanup_confirm_description", cx).to_string(),
        confirm_text: t("profile_backup.clear_rollback", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: true,
    }
}

fn rollback_accepted(outcome: &Value) -> bool {
    outcome.get("accepted").and_then(Value::as_bool) == Some(true)
}

/// The message key of a refused rollback cleanup.
fn rollback_failure_key(outcome: &Value) -> &'static str {
    outcome
        .get("error")
        .and_then(|e| e.get("code"))
        .and_then(Value::as_str)
        .map_or("profile_backup.rollback_error.io", |code| {
            profile_restore_rollback_error_key(code)
        })
}

/// The message key of a refused restore step (`failure.code`).
fn restore_failure_of(outcome: &Value) -> &'static str {
    outcome
        .get("failure")
        .and_then(|f| f.get("code"))
        .and_then(Value::as_str)
        .map_or("profile_backup.error.unknown", profile_restore_failure_key)
}

fn rollback_of(state: &Value) -> (u32, bool) {
    (
        state.get("count").and_then(Value::as_u64).unwrap_or(0) as u32,
        state
            .get("cleanupAllowed")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    )
}

fn folder_options() -> PathPromptOptions {
    PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: None,
    }
}

// ------------------------------------------------------------------ Views

fn medium_short() -> DateOptions {
    DateOptions::new()
        .date_style(FormatStyle::Medium)
        .time_style(FormatStyle::Short)
}

fn heading(title: SharedString, description: SharedString, cx: &App) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .text_size(px(text::SM))
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        )
        .child(
            div()
                .mt(px(4.))
                .text_size(px(text::XS))
                .line_height(px(text::XS * 1.625))
                .text_color(theme(cx).palette().get("muted-foreground"))
                .child(description),
        )
        .into_any_element()
}

impl ProfileBackupDialog {
    fn status_alert(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let status = &self.status;
        let running = status.running();
        let title = t(status_title_key(&status.state, status.kind.as_deref()), cx);
        let phase_label = t(
            profile_backup_phase_key(
                status.kind.as_deref(),
                status.phase.as_deref(),
                status.percent,
            ),
            cx,
        );
        let fg = if running {
            p.get("card-foreground")
        } else {
            p.get("destructive")
        };
        let body: AnyElement = if running {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .pt(px(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(text::XS))
                        .text_color(p.get("muted-foreground"))
                        .children(status.percent.is_none().then(|| {
                            spinner_sized("profile-backup-spinner", 12., p.get("muted-foreground"))
                        }))
                        .child(phase_label),
                )
                .children(
                    status
                        .percent
                        .map(|percent| progress(f32::from(percent), 560., cx)),
                )
                .child(
                    div()
                        .text_size(px(text::XS))
                        .line_height(px(text::XS * 1.625))
                        .text_color(p.get("muted-foreground"))
                        .child(t("profile_backup.background_backup_notice", cx)),
                )
                .into_any_element()
        } else {
            let key = profile_backup_error_key(status.error_code.as_deref().unwrap_or(""));
            let retryable = status.state == "retryable";
            let running_action = self.action_running;
            let (discard, retry, dismiss) = (cx.entity(), cx.entity(), cx.entity());
            let buttons = if retryable {
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new(
                            "profile-backup-discard",
                            t("profile_backup.discard_backup", cx),
                        )
                        .size(ButtonSize::Sm)
                        .variant(ButtonVariant::Outline)
                        .disabled(running_action)
                        .on_click(move |_, window, cx| {
                            discard.update(cx, |d, cx| d.status_action("discard", window, cx))
                        }),
                    )
                    .child(
                        Button::new("profile-backup-retry", t("profile_backup.retry_save", cx))
                            .size(ButtonSize::Sm)
                            .disabled(running_action)
                            .on_click(move |_, window, cx| {
                                retry.update(cx, |d, cx| d.status_action("retry", window, cx))
                            }),
                    )
            } else {
                div().flex().flex_wrap().justify_end().gap(px(8.)).child(
                    Button::new(
                        "profile-backup-dismiss",
                        t("profile_backup.dismiss_error", cx),
                    )
                    .size(ButtonSize::Sm)
                    .disabled(running_action)
                    .on_click(move |_, window, cx| {
                        dismiss.update(cx, |d, cx| d.status_action("dismiss", window, cx))
                    }),
                )
            };
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .pt(px(4.))
                .child(
                    div()
                        .text_size(px(text::XS))
                        .line_height(px(text::XS * 1.625))
                        .child(t(key, cx)),
                )
                .children(status.error_path.clone().map(|path| {
                    div()
                        .rounded(radius_md())
                        .border_1()
                        .border_color(p.get("border"))
                        .bg(p.alpha("background", 60.))
                        .p(px(8.))
                        .text_size(px(text::XS))
                        .child(path)
                }))
                .child(buttons)
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.get("card"))
            .px(px(10.))
            .py(px(8.))
            .text_size(px(text::SM))
            .text_color(fg)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(title)
                    .children(status.percent.filter(|_| running).map(|percent| {
                        div()
                            .text_size(px(text::XS))
                            .text_color(p.get("muted-foreground"))
                            .child(format!("{percent}%"))
                    })),
            )
            .child(body)
            .into_any_element()
    }

    /// `BackupPath`.
    fn backup_path(&self, disabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let value = self
            .settings
            .as_ref()
            .map(|s| s.target_dir.clone())
            .unwrap_or_default();
        let choose = cx.entity();
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(32.))
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("input"))
            .pl(px(10.))
            .pr(px(4.))
            .when(disabled, |el| el.opacity(0.5))
            .child(icon("folder-open", 16., p.get("muted-foreground")))
            .child(if value.is_empty() {
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(text::SM))
                    .text_color(p.get("muted-foreground"))
                    .child(t("profile_backup.location_not_set", cx))
            } else {
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(text::SM))
                    .child(value)
            })
            .child(
                Button::new(
                    "profile-backup-folder",
                    t("profile_backup.change_folder", cx),
                )
                .size(ButtonSize::Sm)
                .variant(ButtonVariant::Ghost)
                .disabled(disabled)
                .on_click(move |_, window, cx| {
                    choose.update(cx, |d, cx| d.choose_folder(window, cx))
                }),
            )
            .into_any_element()
    }

    /// `ProfileRestoreRollbackCleanup`.
    fn rollback_cleanup(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (count, allowed) = self.rollback?;
        if count == 0 {
            return None;
        }
        let p = theme(cx).palette().clone();
        let clear = cx.entity();
        let description = if allowed {
            "profile_backup.rollback_retained_description"
        } else {
            "profile_backup.rollback_cleanup_protected"
        };
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .rounded(radius_md())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.alpha("muted", 30.))
                .p(px(12.))
                .child(heading(
                    t("profile_backup.rollback_data_retained", cx),
                    t(description, cx),
                    cx,
                ))
                .child(
                    Button::new(
                        "profile-backup-clear-rollback",
                        t("profile_backup.clear_rollback", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .disabled(self.cleanup_running || !allowed)
                    .on_click(move |_, window, cx| {
                        clear.update(cx, |d, cx| d.clear_rollback(window, cx))
                    }),
                )
                .into_any_element(),
        )
    }
}

impl Render for ProfileBackupDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.rollback_seen.changed() {
            self.refresh_rollback(cx);
        }
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let disabled = self.disabled();
        let auto = self.settings.as_ref().is_some_and(|s| s.auto_enabled);
        let (toggle, manual, restore) = (cx.entity(), cx.entity(), cx.entity());
        let last = self
            .settings
            .as_ref()
            .and_then(|s| s.last_auto_at.clone())
            .map(|at| {
                format_date_time(
                    at.as_str(),
                    &medium_short(),
                    &date_prefs(self.session.read(cx)),
                    None,
                    "",
                )
            })
            .unwrap_or_else(|| t("profile_backup.no_automatic_backup", cx).to_string());

        let auto_row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(label(t("profile_backup.automatic", cx), cx))
                    .child(field_description(
                        t("profile_backup.automatic_description", cx),
                        cx,
                    )),
            )
            .child(
                Switch::new("profile-backup-automatic", auto)
                    .disabled(disabled)
                    .on_change(move |checked, window, cx| {
                        toggle.update(cx, |d, cx| d.set_auto_enabled(checked, window, cx))
                    }),
            );

        // A number edited while a save runs is queued, so the save does not
        // disable its field.
        let numbers_disabled = self.loading || self.settings.is_none() || self.status.running();

        let numbers = div()
            .flex()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label(t("profile_backup.interval", cx), cx))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                NumberField::new("profile-backup-interval", &self.interval)
                                    .min(1.)
                                    .max(30.)
                                    .width(160.)
                                    .disabled(numbers_disabled),
                            )
                            .child(
                                div()
                                    .text_size(px(text::SM))
                                    .text_color(muted)
                                    .child(t("profile_backup.days", cx)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label(t("profile_backup.keep_count", cx), cx))
                    .child(
                        NumberField::new("profile-backup-keep-count", &self.keep)
                            .min(2.)
                            .max(30.)
                            .width(160.)
                            .disabled(numbers_disabled),
                    ),
            );

        let settings_section = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(auto_row)
            .children((self.status.state != "idle").then(|| self.status_alert(cx)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .text_size(px(text::XS))
                                    .child(icon("calendar-clock", 16., muted))
                                    .child(
                                        div()
                                            .text_color(muted)
                                            .child(t("profile_backup.last_automatic_backup", cx)),
                                    )
                                    .child(div().font_weight(FontWeight::MEDIUM).child(last)),
                            )
                            .child(self.backup_path(disabled, cx)),
                    )
                    .child(numbers),
            );

        let manual_section = div()
            .flex()
            .items_center()
            .gap(px(16.))
            .child(heading(
                t("profile_backup.manual_backup", cx),
                t("profile_backup.manual_backup_description", cx),
                cx,
            ))
            .child(
                Button::new("profile-backup-now", t("profile_backup.backup_now", cx))
                    .icon("save")
                    .disabled(disabled || self.starting_manual)
                    .on_click(move |_, window, cx| {
                        manual.update(cx, |d, cx| d.start_manual_backup(window, cx))
                    }),
            );

        let restore_section = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(heading(
                        t("profile_backup.restore", cx),
                        t("profile_backup.restore_description", cx),
                        cx,
                    ))
                    .child(
                        Button::new(
                            "profile-backup-restore",
                            t("profile_backup.restore_from_backup", cx),
                        )
                        .variant(ButtonVariant::Outline)
                        .icon("rotate-ccw")
                        .disabled(disabled || self.selecting_restore)
                        .on_click(move |_, window, cx| {
                            restore.update(cx, |d, cx| d.select_backup_to_restore(window, cx))
                        }),
                    ),
            )
            .children(self.rollback_cleanup(cx));

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .pb(px(16.))
                    .border_b_1()
                    .border_color(p.get("border"))
                    .child(
                        div()
                            .text_size(px(text::BASE))
                            .font_weight(FontWeight::MEDIUM)
                            .child(t("profile_backup.header", cx)),
                    )
                    .child(field_description(
                        t("profile_backup.tools_description", cx),
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .child(settings_section)
                    .child(separator(cx))
                    .child(manual_section)
                    .child(separator(cx))
                    .child(restore_section),
            )
    }
}

// ------------------------------------------------------------ Restore flow

#[derive(Clone, Debug, PartialEq)]
enum Flow {
    Validating,
    /// The validated backup: `(createdAt, appVersion, dbVersion,
    /// sourceFileName, stagedSha256)`.
    Confirm(Box<Validated>),
    Preparing,
}

#[derive(Clone, Debug, PartialEq)]
struct Validated {
    created_at: String,
    app_version: String,
    db_version: String,
    source_file_name: String,
    staged_sha256: String,
}

impl Validated {
    fn parse(value: &Value) -> Option<Self> {
        let manifest = value.get("manifest")?;
        Some(Self {
            created_at: string(manifest, "createdAt").unwrap_or_default(),
            app_version: string(manifest, "appVersion").unwrap_or_default(),
            db_version: manifest
                .get("dbVersion")
                .map(|v| v.to_string())
                .unwrap_or_default(),
            source_file_name: string(value, "sourceFileName").unwrap_or_default(),
            staged_sha256: string(value, "stagedSha256")?,
        })
    }
}

/// `lastRestoreProgressRevision`: kept for the whole run, so a progress
/// event an earlier flow already showed is not shown again.
static LAST_PROGRESS_REVISION: AtomicI64 = AtomicI64::new(-1);

/// `RESTORE_PHASE_KEYS`.
pub fn restore_phase_key(phase: &str) -> Option<&'static str> {
    match phase {
        "copyArchive" => Some("profile_backup.restore_progress_copy"),
        "extractDatabase" => Some("profile_backup.restore_progress_extract"),
        "checkDatabase" => Some("profile_backup.restore_progress_database_check"),
        "verifyStaging" => Some("profile_backup.restore_progress_verify_staging"),
        _ => None,
    }
}

/// A `ProfileRestoreProgress` as the view needs it: the stage's label key
/// and the percentage, when known.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RestoreProgress {
    label_key: &'static str,
    percent: Option<u8>,
}

/// `applyRestoreProgress`: whether `value` is newer than the last one shown
/// and belongs to `operation` (`restoreOperationForFlow`). Returns the
/// progress to show and records its revision.
fn accept_progress(
    value: &Value,
    operation: Option<&str>,
    last_revision: &AtomicI64,
) -> Option<RestoreProgress> {
    let revision = value.get("revision").and_then(Value::as_i64)?;
    if revision <= last_revision.load(Ordering::Relaxed)
        || operation != value.get("operation").and_then(Value::as_str)
    {
        return None;
    }
    let label_key = restore_phase_key(value.get("phase").and_then(Value::as_str)?)?;
    last_revision.store(revision, Ordering::Relaxed);
    Some(RestoreProgress {
        label_key,
        percent: value
            .get("percent")
            .and_then(Value::as_u64)
            .map(|p| p.min(100) as u8),
    })
}

struct RestoreFlow {
    session: Entity<Session>,
    flow: Flow,
    /// `restoreProgress`.
    progress: Option<RestoreProgress>,
    /// Follows the session's `profileRestoreProgress` slice.
    _progress_sub: Subscription,
    /// Shared with the dialog's `on_close`: the staged backup is discarded
    /// when the dialog closes while it waits for the confirmation.
    confirming: Rc<Cell<bool>>,
}

/// Opens the restore dialog for the picked backup and validates it
/// (`validateProfileRestore`).
fn open_restore_flow(session: &Entity<Session>, path: PathBuf, window: &mut Window, cx: &mut App) {
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    let confirming = Rc::new(Cell::new(false));
    let flow = cx.new(|cx| RestoreFlow {
        session: session.clone(),
        flow: Flow::Validating,
        progress: None,
        _progress_sub: cx.observe(session, |f: &mut RestoreFlow, _, cx| f.follow_progress(cx)),
        confirming: confirming.clone(),
    });
    let mut spec = host::DialogSpec::popover(width_lg);
    spec.close_button = false;
    // Closing from the confirmation discards the staged backup
    // (`cancelRestore`).
    let discard_backend = backend.clone();
    spec.on_close = Some(Box::new(move |_, cx| {
        if !confirming.replace(false) {
            return;
        }
        let backend = discard_backend;
        cx.spawn(async move |cx| {
            let discarded = backend
                .call(|h| h.profile_backup().discard_staged_restore().is_ok())
                .await
                .unwrap_or(false);
            if !discarded {
                cx.update(|cx| {
                    let title = t("profile_backup.error.io", cx);
                    toast(ToastKind::Error, title, cx);
                });
            }
        })
        .detach();
    }));
    host::open(RESTORE_DIALOG, flow.clone(), spec, window, cx);
    host::set_busy(RESTORE_DIALOG, true, cx);
    let target = path.to_string_lossy().into_owned();
    window
        .spawn(cx, async move |cx| {
            let outcome = backend
                .call(move |h| {
                    h.profile_backup()
                        .validate_restore(target)
                        .map(|o| serde_json::to_value(o).unwrap_or(Value::Null))
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = flow.update_in(cx, |f, window, cx| {
                let validated = match &outcome {
                    Some(Ok(value)) => value.get("validation").and_then(Validated::parse),
                    _ => None,
                };
                host::set_busy(RESTORE_DIALOG, false, cx);
                match validated {
                    Some(validated) => {
                        f.flow = Flow::Confirm(Box::new(validated));
                        f.progress = None;
                        f.confirming.set(true);
                        cx.notify();
                    }
                    None => {
                        let key = match &outcome {
                            Some(Ok(value)) => restore_failure_of(value),
                            _ => "profile_backup.restore_validation_failed",
                        };
                        host::close(RESTORE_DIALOG, window, cx);
                        toast(ToastKind::Error, t(key, cx), cx);
                    }
                }
            });
        })
        .detach();
}

impl RestoreFlow {
    /// `applyRestoreProgress` for the session's latest progress event.
    fn follow_progress(&mut self, cx: &mut Context<Self>) {
        let operation = match self.flow {
            Flow::Validating => Some("validate"),
            Flow::Preparing => Some("prepare"),
            Flow::Confirm(_) => None,
        };
        let Some(value) = self
            .session
            .read(cx)
            .ancillary
            .get("profileRestoreProgress")
            .cloned()
        else {
            return;
        };
        if let Some(progress) = accept_progress(&value, operation, &LAST_PROGRESS_REVISION) {
            self.progress = Some(progress);
            cx.notify();
        }
    }

    /// `confirmRestore`: asks the backend to prepare the restore and, when
    /// it needs a restart, restarts.
    fn confirm_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Flow::Confirm(validated) = self.flow.clone() else {
            return;
        };
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.flow = Flow::Preparing;
        self.progress = None;
        self.confirming.set(false);
        host::set_busy(RESTORE_DIALOG, true, cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = backend
                .call(move |h| {
                    let request = h.profile_backup().request_restore(validated.staged_sha256);
                    (
                        serde_json::to_value(&request.outcome).unwrap_or(Value::Null),
                        request.restart_required,
                    )
                })
                .await;
            let _ = this.update_in(cx, |_, window, cx| {
                let accepted = result
                    .as_ref()
                    .is_some_and(|(outcome, _)| outcome.get("validation").is_some());
                match result {
                    Some((_, true)) if accepted => cx.restart(),
                    Some((_, false)) if accepted => {}
                    other => {
                        let key = match other {
                            Some((outcome, _)) => restore_failure_of(&outcome),
                            None => "profile_backup.restore_request_failed",
                        };
                        host::set_busy(RESTORE_DIALOG, false, cx);
                        host::close(RESTORE_DIALOG, window, cx);
                        toast(ToastKind::Error, t(key, cx), cx);
                    }
                }
            });
        })
        .detach();
    }
}

impl Render for RestoreFlow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let (title, description) = match self.flow {
            Flow::Validating => (
                "profile_backup.validating_restore",
                "profile_backup.restore_validation_description",
            ),
            Flow::Confirm(_) => (
                "profile_backup.restore_confirm_title",
                "profile_backup.restore_confirm_description",
            ),
            Flow::Preparing => (
                "profile_backup.preparing_restore",
                "profile_backup.restore_prepare_description",
            ),
        };
        let body: Option<AnyElement> = match &self.flow {
            Flow::Confirm(validated) => {
                let rows = [
                    (
                        t("profile_backup.created_at", cx),
                        format_date_time(
                            validated.created_at.as_str(),
                            &medium_short(),
                            &date_prefs(self.session.read(cx)),
                            None,
                            "",
                        ),
                    ),
                    (
                        t("profile_backup.app_version", cx),
                        validated.app_version.clone(),
                    ),
                    (
                        t("profile_backup.database_version", cx),
                        validated.db_version.clone(),
                    ),
                    (
                        t("profile_backup.source_file", cx),
                        validated.source_file_name.clone(),
                    ),
                ];
                let green = p.get("status-online");
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .rounded(radius_md())
                                .border_1()
                                .border_color(green.opacity(0.25))
                                .bg(green.opacity(0.06))
                                .px(px(12.))
                                .py(px(10.))
                                .text_color(green)
                                .child(icon("circle-check", 20., green))
                                .child(
                                    div()
                                        .child(
                                            div()
                                                .text_size(px(text::SM))
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(t("profile_backup.backup_verified", cx)),
                                        )
                                        .child(
                                            div()
                                                .mt(px(2.))
                                                .text_size(px(text::XS))
                                                .opacity(0.7)
                                                .child(t("profile_backup.checks_passed", cx)),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_x(px(20.))
                                .gap_y(px(12.))
                                .rounded(radius_md())
                                .border_1()
                                .border_color(p.get("border"))
                                .bg(p.alpha("muted", 20.))
                                .p(px(16.))
                                .children(rows.into_iter().map(|(name, value)| {
                                    div()
                                        .w(px(212.))
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.))
                                        .child(
                                            div()
                                                .text_size(px(text::XS))
                                                .text_color(p.get("muted-foreground"))
                                                .child(name),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(text::SM))
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(if value.is_empty() {
                                                    "-".to_string()
                                                } else {
                                                    value
                                                }),
                                        )
                                })),
                        )
                        .into_any_element(),
                )
            }
            _ => {
                let fallback_key = match self.flow {
                    Flow::Preparing => "profile_backup.preparing_restore",
                    _ => "profile_backup.validating_restore",
                };
                // `RestoreProgressView`: the stage label, and a bar once the
                // percentage is known.
                let (label_key, percent) = match &self.progress {
                    Some(progress) => (progress.label_key, progress.percent),
                    None => (fallback_key, None),
                };
                if let Some(percent) = percent {
                    Some(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(16.))
                                    .text_size(px(text::SM))
                                    .child(t(label_key, cx))
                                    .child(
                                        div()
                                            .text_color(p.get("muted-foreground"))
                                            .child(format!("{percent}%")),
                                    ),
                            )
                            .child(progress(f32::from(percent), 464., cx))
                            .into_any_element(),
                    )
                } else {
                    Some(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .text_size(px(text::SM))
                            .text_color(p.get("muted-foreground"))
                            .child(spinner_sized(
                                "profile-restore-spinner",
                                20.,
                                p.get("muted-foreground"),
                            ))
                            .child(t(label_key, cx))
                            .into_any_element(),
                    )
                }
            }
        };
        let footer = matches!(self.flow, Flow::Confirm(_)).then(|| {
            let restore = cx.entity();
            div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .child(
                    Button::new("profile-restore-cancel", t("common.actions.cancel", cx))
                        .variant(ButtonVariant::Outline)
                        .on_click(|_, window, cx| host::close(RESTORE_DIALOG, window, cx)),
                )
                .child(
                    Button::new(
                        "profile-restore-confirm",
                        t("profile_backup.restore_and_restart", cx),
                    )
                    .variant(ButtonVariant::Destructive)
                    .icon("archive-restore")
                    .on_click(move |_, window, cx| {
                        restore.update(cx, |f, cx| f.confirm_restore(window, cx))
                    }),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_none()
                            .size(px(40.))
                            .rounded(radius_lg())
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(p.get("destructive/10"))
                            .child(icon("archive-restore", 20., p.get("destructive"))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(text::BASE))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(t(title, cx)),
                            )
                            .child(field_description(t(description, cx), cx)),
                    ),
            )
            .children(body)
            .children(footer)
    }
}

// ------------------------------------------------------------------ Tests

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use std::path::Path;

    #[test]
    fn an_outcome_is_claimed_once() {
        let announced = AtomicU64::new(0);
        assert!(claim(&announced, 2));
        assert!(!claim(&announced, 2));
        assert!(!claim(&announced, 1));
        assert!(claim(&announced, 3));
    }

    #[test]
    fn error_codes_map_to_their_message_keys() {
        assert_eq!(
            profile_backup_error_key("targetDiskFull"),
            "profile_backup.error.target_disk_full"
        );
        assert_eq!(
            profile_backup_error_key("artifactMissing"),
            "profile_backup.error.backup_unavailable"
        );
        assert_eq!(
            profile_backup_error_key("nope"),
            "profile_backup.error.unknown"
        );
    }

    #[test]
    fn the_phase_label_follows_the_phase_and_percent() {
        assert_eq!(
            profile_backup_phase_key(Some("manual"), Some("deliver"), None),
            "profile_backup.phase_finalize"
        );
        assert_eq!(
            profile_backup_phase_key(Some("manual"), Some("deliver"), Some(40)),
            "profile_backup.phase_deliver"
        );
        assert_eq!(
            profile_backup_phase_key(None, Some("snapshot"), None),
            "profile_backup.phase_snapshot"
        );
        assert_eq!(
            profile_backup_phase_key(Some("auto"), None, None),
            "profile_backup.automatic_running"
        );
        assert_eq!(
            profile_backup_phase_key(Some("manual"), None, None),
            "profile_backup.manual_running"
        );
    }

    #[test]
    fn restore_failures_share_keys_the_way_the_web_does() {
        assert_eq!(
            profile_restore_failure_key("invalidEntries"),
            "profile_backup.error.invalid_archive"
        );
        assert_eq!(
            profile_restore_failure_key("contentHashMismatch"),
            "profile_backup.error.checksum_mismatch"
        );
        assert_eq!(
            profile_restore_failure_key("databaseVersionMismatch"),
            "profile_backup.error.database_corrupt"
        );
        assert_eq!(
            profile_restore_failure_key("stagingCorrupted"),
            "profile_backup.restore_failure.staging_corrupted"
        );
        assert_eq!(
            profile_restore_failure_key("other"),
            "profile_backup.error.unknown"
        );
    }

    #[test]
    fn a_committed_number_is_clamped_and_saved_when_it_differs() {
        let settings = Settings {
            auto_enabled: true,
            interval_days: 7,
            retain_extra: 2,
            target_dir: String::new(),
            last_auto_at: None,
        };
        let commit = |interval, draft, saving| commit_numeric(interval, draft, &settings, saving);
        assert_eq!(commit(true, "7", false), ("7".into(), None));
        assert_eq!(
            commit(true, "99", false),
            ("30".into(), Some(Change::IntervalDays(30)))
        );
        assert_eq!(commit(false, "3", false), ("3".into(), None));
        assert_eq!(
            commit(false, "", false),
            ("2".into(), Some(Change::RetainExtra(1)))
        );
        // Back to the stored value while another value is being saved.
        assert_eq!(
            commit(true, "7", true),
            ("7".into(), Some(Change::IntervalDays(7)))
        );
    }

    #[test]
    fn restore_progress_follows_revision_and_operation() {
        use serde_json::json;
        let last = AtomicI64::new(-1);
        let event = |revision: i64, operation: &str, percent: Value| {
            json!({"revision": revision, "operation": operation, "phase": "copyArchive",
                   "processedBytes": 1, "totalBytes": 2, "percent": percent})
        };
        // The wrong operation is dropped without moving the revision.
        assert_eq!(
            accept_progress(&event(3, "prepare", json!(10)), Some("validate"), &last),
            None
        );
        let first = accept_progress(&event(3, "validate", json!(40)), Some("validate"), &last);
        assert_eq!(
            first,
            Some(RestoreProgress {
                label_key: "profile_backup.restore_progress_copy",
                percent: Some(40)
            })
        );
        // The same or an older revision is not shown again.
        assert_eq!(
            accept_progress(&event(3, "validate", json!(50)), Some("validate"), &last),
            None
        );
        // No percentage: a spinner with the label.
        let unknown = accept_progress(&event(4, "validate", Value::Null), Some("validate"), &last);
        assert_eq!(unknown.map(|p| p.percent), Some(None));
        // The confirmation shows no progress.
        assert_eq!(
            accept_progress(&event(5, "validate", json!(1)), None, &last),
            None
        );
    }

    #[test]
    fn restore_phase_keys_cover_the_phases() {
        assert_eq!(
            restore_phase_key("verifyStaging"),
            Some("profile_backup.restore_progress_verify_staging")
        );
        assert_eq!(restore_phase_key("other"), None);
    }

    #[test]
    fn rollback_errors_only_cover_the_cleanup_codes() {
        assert_eq!(
            profile_restore_rollback_error_key("pendingRestore"),
            "profile_backup.rollback_error.protected"
        );
        assert_eq!(
            profile_restore_rollback_error_key("io"),
            "profile_backup.rollback_error.io"
        );
        assert_eq!(
            profile_restore_rollback_error_key("localDiskFull"),
            "profile_backup.error.unknown"
        );
    }

    #[test]
    fn the_status_title_depends_on_the_state_and_kind() {
        assert_eq!(
            status_title_key("running", Some("auto")),
            "profile_backup.automatic_running"
        );
        assert_eq!(
            status_title_key("running", Some("manual")),
            "profile_backup.manual_running"
        );
        assert_eq!(
            status_title_key("retryable", None),
            "profile_backup.retryable_title"
        );
        assert_eq!(
            status_title_key("error", None),
            "profile_backup.error_title"
        );
        assert_eq!(status_title_key("idle", None), "");
    }

    #[test]
    fn the_manual_backup_file_name_carries_the_local_time() {
        let now = NaiveDate::from_ymd_opt(2026, 3, 4)
            .unwrap()
            .and_hms_opt(5, 6, 7)
            .unwrap();
        assert_eq!(
            manual_backup_default_file_name(now),
            "VRCX-0-backup-20260304-050607.vrcx0backup"
        );
    }

    #[test]
    fn numbers_clamp_and_unreadable_ones_become_the_minimum() {
        assert_eq!(clamp_integer("7", 1, 30), 7);
        assert_eq!(clamp_integer("99", 1, 30), 30);
        assert_eq!(clamp_integer("0", 1, 30), 1);
        assert_eq!(clamp_integer("", 2, 6), 2);
        assert_eq!(clamp_integer("abc", 2, 6), 2);
        assert_eq!(clamp_integer("4.9", 2, 6), 4);
        assert_eq!(clamp_integer("-3", 2, 6), 2);
        // Keep count: up to 30 automatic backups (retain extra 29).
        assert_eq!(clamp_integer("30", 2, 30) - 1, 29);
        assert_eq!(clamp_integer("31", 2, 30) - 1, 29);
    }

    #[test]
    fn a_saved_backup_path_always_ends_in_the_backup_extension() {
        assert_eq!(
            with_fixed_extension(PathBuf::from("D:/b/mine")),
            Path::new("D:/b/mine.vrcx0backup")
        );
        assert_eq!(
            with_fixed_extension(PathBuf::from("D:/b/mine.vrcx0backup")),
            Path::new("D:/b/mine.vrcx0backup")
        );
        assert_eq!(
            with_fixed_extension(PathBuf::from("D:/b/mine.zip")),
            Path::new("D:/b/mine.vrcx0backup")
        );
    }

    #[test]
    fn the_status_reads_from_the_backend_json() {
        let status = Status::parse(&serde_json::json!({
            "revision": 4, "state": "retryable", "kind": "auto", "phase": null,
            "percent": null, "error": { "code": "targetDiskFull", "path": "D:/b" },
            "lastOutcome": { "revision": 3, "kind": "auto", "succeeded": false,
                "fileName": null, "errorCode": "io" }
        }));
        assert_eq!(status.state, "retryable");
        assert_eq!(status.error_code.as_deref(), Some("targetDiskFull"));
        assert_eq!(status.error_path.as_deref(), Some("D:/b"));
        assert_eq!(status.outcome.as_ref().map(|o| o.revision), Some(3));
        assert!(!status.running());
    }

    #[test]
    fn the_settings_read_from_the_backend_json() {
        let settings = Settings::parse(&serde_json::json!({
            "autoEnabled": true, "autoIntervalDays": 7, "autoRetainExtra": 2,
            "autoTargetDir": "D:/b", "lastAutoAt": "2026-01-02T03:04:05Z"
        }))
        .unwrap();
        assert!(settings.auto_enabled);
        assert_eq!((settings.interval_days, settings.retain_extra), (7, 2));
        assert_eq!(
            settings.last_auto_at.as_deref(),
            Some("2026-01-02T03:04:05Z")
        );
    }

    #[test]
    fn a_validated_backup_needs_its_staged_hash() {
        let value = serde_json::json!({
            "manifest": { "createdAt": "2026-01-02T03:04:05Z", "appVersion": "1.2.3", "dbVersion": 9 },
            "sourceFileName": "a.vrcx0backup", "stagedSha256": "abc"
        });
        let validated = Validated::parse(&value).unwrap();
        assert_eq!(validated.db_version, "9");
        assert_eq!(validated.staged_sha256, "abc");
        assert!(Validated::parse(&serde_json::json!({ "manifest": {} })).is_none());
    }
}
