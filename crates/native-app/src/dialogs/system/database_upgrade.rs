//! `DatabaseUpgradeDialog.tsx`, `DatabaseMaintenanceDialog.tsx` and
//! `services/databaseUpgradeService.ts`: the dialog that runs while the
//! database upgrades (an indeterminate bar, the stage after eight seconds),
//! offers the legacy VRCX migration, and blocks on a failed upgrade or a
//! database from a newer app (retry, a fresh database, update, Discord).
//!
//! The upgrade changes the user's database, so nothing here starts on its
//! own: the shell calls [`initialize`] where the web's
//! `initializeDatabaseUpgradeFlow` ran (before the session starts), and every
//! further step (run, retry, migrate, fresh start) follows a button.
#![allow(clippy::type_complexity)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, relative, Animation, AnimationExt as _, AnyElement, AnyWindowHandle, App,
    Context, Entity, FontWeight, SharedString, Window,
};
use serde_json::Value;
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};
use vrcx_0_runtime_host_desktop::{
    DatabaseUpgradeLifecycle, LegacyMigrationLifecycle, LegacyMigrationRequestMode,
};

use crate::dialogs::host;
use crate::entity::actions::toast;
use crate::entity::modal::{confirm, Confirm};
use crate::session::Session;

const DIALOG: &str = "database-upgrade";
const MAINTENANCE_DIALOG: &str = "database-maintenance";
/// `STAGE_DETAIL_REVEAL_MS`.
const STAGE_DETAIL_REVEAL: Duration = Duration::from_millis(8000);
/// `DATABASE_UPGRADE_DIALOG_OPEN_DELAY_MS`.
const OPEN_DELAY: Duration = Duration::from_millis(400);
/// `DATABASE_UPGRADE_DIALOG_MIN_VISIBLE_MS`.
const MIN_VISIBLE: Duration = Duration::from_millis(600);
const ISSUE_URL: &str = "https://github.com/Map1en/VRCX-0/issues/new?template=bug_report.yml";
const DISCORD_URL: &str = "https://discord.gg/fehKP3SVPN";
const RELEASES_URL: &str = "https://github.com/Map1en/VRCX-0/releases";

// ------------------------------------------------------------------- Model

/// `databaseUpgrade.phase`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Running,
    ConfirmLegacyMigration,
    Restarting,
    Error,
    NewerSchema,
    Completed,
}

/// `runtimeStore.databaseUpgrade`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpgradeState {
    pub open: bool,
    pub phase: Phase,
    pub from_version: i64,
    pub to_version: i64,
    pub stage: String,
    pub detail: String,
    pub failure_reason: String,
    pub retryable: bool,
    pub fresh_start_available: bool,
    pub failure_log_path: String,
    pub failed_work_db_path: String,
}

impl UpgradeState {
    pub fn is_busy(&self) -> bool {
        matches!(self.phase, Phase::Running | Phase::Restarting)
    }

    pub fn is_error(&self) -> bool {
        self.phase == Phase::Error
    }

    pub fn is_newer_schema(&self) -> bool {
        self.phase == Phase::NewerSchema
    }

    /// The dialog cannot be dismissed: a newer-schema block, or a failure
    /// with a way forward.
    pub fn is_blocking_failure(&self) -> bool {
        self.is_newer_schema()
            || (self.is_error() && (self.retryable || self.fresh_start_available))
    }

    /// The failure record (reason, work database, log path) shows.
    pub fn shows_failure_view(&self) -> bool {
        self.is_error() || !self.failure_log_path.is_empty()
    }
}

/// `getDatabaseUpgradeTitleKey`.
pub fn title_key(phase: Phase) -> &'static str {
    match phase {
        Phase::ConfirmLegacyMigration => "message.database.migration_found_title",
        Phase::Restarting => "message.database.migration_restarting_title",
        Phase::Error => "message.database.upgrade_failed_title",
        Phase::NewerSchema => "message.database.newer_schema_title",
        _ => "message.database.upgrade_in_progress_title",
    }
}

/// `DATABASE_UPGRADE_STAGE_KEYS`: the stage names the backend reports.
pub fn stage_key(stage: &str) -> Option<&'static str> {
    Some(match stage {
        "preflight" => "message.database.upgrade_stage.preflight",
        "prepareLegacySnapshot" => "message.database.upgrade_stage.prepare_legacy_snapshot",
        "prepareLegacyConfiguration" => {
            "message.database.upgrade_stage.prepare_legacy_configuration"
        }
        "finalizeLegacyMigration" => "message.database.upgrade_stage.finalize_legacy_migration",
        "initializeSchema" => "message.database.upgrade_stage.initialize_schema",
        "createWorkCopy" => "message.database.upgrade_stage.create_work_copy",
        "legacySchemaMigration" => "message.database.upgrade_stage.legacy_schema_migration",
        "legacyPerformanceIndexes" => "message.database.upgrade_stage.legacy_performance_indexes",
        "globalPerformanceIndexes" => "message.database.upgrade_stage.global_performance_indexes",
        "notificationPerformanceIndexes" => {
            "message.database.upgrade_stage.notification_performance_indexes"
        }
        "schemaMigrations" => "message.database.upgrade_stage.schema_migrations",
        "optimize" => "message.database.upgrade_stage.optimize",
        "writeVersion" => "message.database.upgrade_stage.write_version",
        "commit" => "message.database.upgrade_stage.commit",
        "repairData" => "message.database.upgrade_stage.repair_data",
        _ => return None,
    })
}

/// The footer's buttons, left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FooterAction {
    SkipMigration,
    MigrateAndRestart,
    /// The small ghost "use a new database" of a newer-schema block.
    UseNewDatabaseGhost,
    ContactDiscord,
    UpdateToLatest,
    /// The destructive "use a new database" of a failed upgrade.
    UseNewDatabase,
    Retry,
    RestartApp,
    Close,
}

/// What the footer offers in a state.
pub fn footer_actions(state: &UpgradeState) -> Vec<FooterAction> {
    if state.phase == Phase::ConfirmLegacyMigration {
        return vec![FooterAction::SkipMigration, FooterAction::MigrateAndRestart];
    }
    if state.is_newer_schema() {
        return vec![
            FooterAction::UseNewDatabaseGhost,
            FooterAction::ContactDiscord,
            FooterAction::UpdateToLatest,
        ];
    }
    if state.is_error() {
        let mut actions = Vec::new();
        if state.fresh_start_available {
            actions.push(FooterAction::UseNewDatabase);
        }
        if state.retryable {
            actions.push(FooterAction::Retry);
        }
        if !state.fresh_start_available && !state.retryable {
            actions.push(FooterAction::RestartApp);
        }
        return actions;
    }
    vec![FooterAction::Close]
}

/// Which way a finished upgrade went (`DatabaseUpgradeRunResult.status`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// `current` or `upgraded`: the database is ready.
    Ready {
        upgraded: bool,
    },
    NewerSchema,
    Failed,
}

/// `handleDatabaseUpgradeResult`'s branch for a run result.
pub fn outcome_of(result: &Value) -> Outcome {
    match result.get("status").and_then(Value::as_str) {
        Some("current") => Outcome::Ready { upgraded: false },
        Some("upgraded") => Outcome::Ready { upgraded: true },
        Some("newerSchema") => Outcome::NewerSchema,
        _ => Outcome::Failed,
    }
}

/// `shouldShowProgress` of `setRunningState`: the dialog shows for an
/// upgrade that is needed or running, or a pending repair.
pub fn preflight_shows_progress(preflight: &Value, force_open: bool) -> bool {
    force_open
        || matches!(
            preflight.get("status").and_then(Value::as_str),
            Some("upgradeRequired" | "running")
        )
        || preflight
            .get("repairPending")
            .and_then(Value::as_bool)
            .unwrap_or(false)
}

fn number(value: &Value, key: &str) -> i64 {
    value.get(key).and_then(Value::as_i64).unwrap_or(0)
}

fn string(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

// ------------------------------------------------------------------ Dialog

/// The dialog and its flow state.
pub struct DatabaseUpgradeDialog {
    state: UpgradeState,
    /// `legacyChoicePending`.
    legacy_choice_pending: bool,
    /// `updating` and `updateNotice`.
    updating: bool,
    update_notice: String,
    /// When the busy phase began (`useDelayedFlag`).
    busy_since: Option<Instant>,
    /// `dialogOpenedAt`.
    opened_at: Option<Instant>,
    /// `dialogOpenTimer`: a newer token cancels an older timer.
    open_token: u64,
    /// The flow whose steps the buttons run.
    flow: Option<Flow>,
}

/// The pieces every flow step needs.
#[derive(Clone)]
pub struct Flow {
    session: Entity<Session>,
    dialog: Entity<DatabaseUpgradeDialog>,
    handle: AnyWindowHandle,
    /// `databaseReady`.
    ready: Arc<dyn Fn(bool, &mut App)>,
}

/// A lifecycle that only notes the request: the restart is the UI's
/// (`cx.restart()`), on the call's success.
#[derive(Default)]
struct NoteLifecycle {
    restart: AtomicBool,
}

impl DatabaseUpgradeLifecycle for NoteLifecycle {
    fn stop_runtime_services(&self) {}
    fn request_restart(&self) {
        self.restart.store(true, Ordering::SeqCst);
    }
}

struct NoteLegacyLifecycle;

impl LegacyMigrationLifecycle for NoteLegacyLifecycle {
    fn stop_runtime_services(&self) {}
    fn request_restart(&self) {}
}

/// `initializeDatabaseUpgradeFlow`: reads the preflight and runs what it
/// asks for. `ready(true)` once the database is usable (`databaseReady`),
/// `ready(false)` when the dialog is blocking on a choice or a failure.
/// Starts the upgrade when one is needed, so only the shell's startup (the
/// web's `useAppStartup`) may call it.
pub fn initialize(
    session: &Entity<Session>,
    ready: impl Fn(bool, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    // `databaseReady` is false until the flow says otherwise: the login
    // page and the startup auto-login wait for it (`crate::auth`).
    crate::auth::set_database_ready(false, cx);
    let flow = Flow {
        session: session.clone(),
        dialog: cx.new(|_| DatabaseUpgradeDialog::new()),
        handle: window.window_handle(),
        ready: Arc::new(move |is_ready, cx| {
            crate::auth::set_database_ready(is_ready, cx);
            ready(is_ready, cx);
        }),
    };
    flow.dialog.update(cx, |d, _| d.flow = Some(flow.clone()));
    flow.initialize(cx);
}

/// `DatabaseMaintenanceDialog`: shown while `active` (a maintenance such as
/// a vacuum runs), with no way to dismiss it.
pub fn set_maintenance_active(active: bool, window: &mut Window, cx: &mut App) {
    if active {
        let dialog = cx.new(|_| MaintenanceDialog);
        let mut spec = host::DialogSpec::popover(dialog_width);
        spec.close_button = false;
        host::open(MAINTENANCE_DIALOG, dialog, spec, window, cx);
        host::set_busy(MAINTENANCE_DIALOG, true, cx);
    } else {
        host::close(MAINTENANCE_DIALOG, window, cx);
    }
}

/// `sm:max-w-sm`.
fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    384f32.min(f32::from(viewport.width) - 32.)
}

/// `sm:max-w-lg` for the alerts.
fn alert_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    512f32.min(f32::from(viewport.width) - 32.)
}

impl DatabaseUpgradeDialog {
    fn new() -> Self {
        Self {
            state: UpgradeState::default(),
            legacy_choice_pending: false,
            updating: false,
            update_notice: String::new(),
            busy_since: None,
            opened_at: None,
            open_token: 0,
            flow: None,
        }
    }
}

impl Flow {
    /// `setUpgradeState(patch)`, then the dialog follows `open`.
    fn patch(&self, cx: &mut App, f: impl FnOnce(&mut UpgradeState)) {
        let (want_open, blocked, was_busy, is_busy) = {
            let was = self.dialog.read(cx).state.is_busy();
            self.dialog.update(cx, |d, cx| {
                f(&mut d.state);
                let busy = d.state.is_busy();
                match (was, busy) {
                    (false, true) => d.busy_since = Some(Instant::now()),
                    (true, false) => d.busy_since = None,
                    _ => {}
                }
                cx.notify();
            });
            let d = self.dialog.read(cx);
            (
                d.state.open,
                d.state.is_busy() || d.state.is_blocking_failure(),
                was,
                d.state.is_busy(),
            )
        };
        if !was_busy && is_busy {
            // Re-render once the stage detail may show.
            let dialog = self.dialog.clone();
            cx.spawn(async move |cx| {
                cx.background_executor().timer(STAGE_DETAIL_REVEAL).await;
                cx.update(|cx| dialog.update(cx, |_, cx| cx.notify()));
            })
            .detach();
        }
        let dialog = self.dialog.clone();
        let _ = self.handle.update(cx, move |_, window, cx| {
            let is_open = host::is_open(DIALOG, cx);
            if want_open && !is_open {
                let mut spec = host::DialogSpec::popover(alert_width);
                spec.close_button = false;
                host::open(DIALOG, dialog.clone(), spec, window, cx);
            } else if !want_open && is_open {
                host::close(DIALOG, window, cx);
            }
            host::set_busy(DIALOG, blocked, cx);
        });
    }

    fn open_now(&self, cx: &mut App) {
        self.dialog.update(cx, |d, _| {
            d.open_token += 1;
            d.opened_at.get_or_insert_with(Instant::now);
        });
        self.patch(cx, |s| s.open = true);
    }

    fn cancel_scheduled_open(&self, cx: &mut App) {
        self.dialog.update(cx, |d, _| d.open_token += 1);
    }

    /// `scheduleDialogOpen`: the dialog opens after 400 ms unless the
    /// upgrade is over by then.
    fn schedule_open(&self, cx: &mut App) {
        let token = self.dialog.update(cx, |d, _| {
            if d.opened_at.is_some() {
                return None;
            }
            d.open_token += 1;
            Some(d.open_token)
        });
        let Some(token) = token else {
            return;
        };
        let flow = self.clone();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(OPEN_DELAY).await;
            cx.update(|cx| {
                let still = flow.dialog.update(cx, |d, _| {
                    let ok = d.open_token == token;
                    if ok {
                        d.opened_at = Some(Instant::now());
                    }
                    ok
                });
                if still {
                    flow.patch(cx, |s| s.open = true);
                }
            });
        })
        .detach();
    }

    /// `closeDialogAfterMinimumVisibleTime`.
    async fn close_after_minimum(&self, cx: &mut gpui::AsyncApp) {
        let remaining = cx.update(|cx| {
            self.cancel_scheduled_open(cx);
            let opened = self.dialog.update(cx, |d, _| d.opened_at.take());
            opened.and_then(|at| MIN_VISIBLE.checked_sub(at.elapsed()))
        });
        if let Some(remaining) = remaining {
            cx.background_executor().timer(remaining).await;
        }
        cx.update(|cx| self.patch(cx, |s| s.open = false));
    }

    /// `setRunningState`.
    fn set_running(&self, preflight: Option<&Value>, force_open: bool, cx: &mut App) {
        let (from, to) = preflight
            .map(|p| (number(p, "fromVersion"), number(p, "toVersion")))
            .unwrap_or((0, 0));
        let show = preflight.is_some_and(|p| preflight_shows_progress(p, force_open)) || force_open;
        self.patch(cx, |s| {
            s.phase = Phase::Running;
            s.from_version = from;
            s.to_version = to;
            s.stage = "preflight".into();
            s.detail.clear();
            s.failure_reason.clear();
            s.retryable = false;
            s.fresh_start_available = false;
            s.failure_log_path.clear();
            s.failed_work_db_path.clear();
        });
        if !show {
            self.cancel_scheduled_open(cx);
            self.patch(cx, |s| s.open = false);
        } else if force_open {
            self.open_now(cx);
        } else {
            self.schedule_open(cx);
        }
    }

    /// `blockOnFailedUpgrade`.
    async fn block_on_failed(
        &self,
        failed: Option<&Value>,
        fallback: Option<String>,
        versions: Option<(i64, i64)>,
        retryable: bool,
        fresh_start_available: Option<bool>,
        cx: &mut gpui::AsyncApp,
    ) -> bool {
        let log_path = self.failure_log_path(cx).await;
        cx.update(|cx| {
            let description = if failed.is_some() {
                t(
                    "service.database_upgrade_service.error.failed_upgrade_description",
                    cx,
                )
                .to_string()
            } else {
                fallback.clone().unwrap_or_else(|| {
                    t(
                        "service.database_upgrade_service.error.apply_upgrade_failed",
                        cx,
                    )
                    .to_string()
                })
            };
            let (from, to) = failed
                .map(|f| (number(f, "fromVersion"), number(f, "toVersion")))
                .or(versions)
                .unwrap_or((0, 0));
            let reason = failed.map(|f| string(f, "reason")).unwrap_or_default();
            let work_db = failed.map(|f| string(f, "workDbPath")).unwrap_or_default();
            let fresh = fresh_start_available.unwrap_or(failed.is_some());
            self.open_now(cx);
            self.patch(cx, |s| {
                s.phase = Phase::Error;
                s.from_version = from;
                s.to_version = to;
                s.detail = description;
                s.failure_reason = reason;
                s.retryable = retryable;
                s.fresh_start_available = fresh;
                if !log_path.is_empty() {
                    s.failure_log_path = log_path;
                }
                if !work_db.is_empty() {
                    s.failed_work_db_path = work_db;
                }
            });
            (self.ready)(false, cx);
        });
        false
    }

    /// `blockOnNewerSchema`.
    fn block_on_newer(&self, from: i64, to: i64, cx: &mut App) -> bool {
        let detail = t_with(
            "service.database_upgrade_service.error.newer_schema_requires_newer_app",
            &[("value", from.to_string()), ("value2", to.to_string())],
            cx,
        )
        .to_string();
        self.open_now(cx);
        self.patch(cx, |s| {
            s.phase = Phase::NewerSchema;
            s.from_version = from;
            s.to_version = to;
            s.stage.clear();
            s.detail = detail;
            s.failure_reason.clear();
            s.retryable = false;
            s.fresh_start_available = true;
            s.failure_log_path.clear();
            s.failed_work_db_path.clear();
        });
        (self.ready)(false, cx);
        false
    }

    /// `getFailureLogPath`.
    async fn failure_log_path(&self, cx: &mut gpui::AsyncApp) -> String {
        let backend = cx.update(|cx| self.session.read(cx).backend.clone());
        match backend {
            Some(backend) => backend
                .call(|h| h.database_upgrade().failure_log_path())
                .await
                .unwrap_or_default(),
            None => String::new(),
        }
    }

    /// `completeDatabaseUpgrade`.
    async fn complete(&self, result: &Value, cx: &mut gpui::AsyncApp) -> bool {
        let upgraded = result.get("status").and_then(Value::as_str) == Some("upgraded");
        if let Some(warning) = result.get("repairWarning").and_then(Value::as_str) {
            tracing::warn!("Database data repair will be retried on the next startup: {warning}");
        }
        let (from, to) = (number(result, "fromVersion"), number(result, "toVersion"));
        cx.update(|cx| {
            let detail = if upgraded {
                t(
                    "service.database_upgrade_service.success.database_update_complete",
                    cx,
                )
            } else {
                t(
                    "service.database_upgrade_service.label.database_schema_is_current",
                    cx,
                )
            }
            .to_string();
            self.patch(cx, |s| {
                *s = UpgradeState {
                    open: s.open,
                    phase: Phase::Completed,
                    from_version: from,
                    to_version: to,
                    stage: "commit".into(),
                    detail,
                    ..Default::default()
                };
            });
        });
        self.close_after_minimum(cx).await;
        cx.update(|cx| (self.ready)(true, cx));
        true
    }

    /// `handleDatabaseUpgradeResult`.
    async fn handle_result(&self, result: Value, cx: &mut gpui::AsyncApp) -> bool {
        match outcome_of(&result) {
            Outcome::Ready { .. } => self.complete(&result, cx).await,
            Outcome::NewerSchema => {
                let (from, to) = (number(&result, "fromVersion"), number(&result, "toVersion"));
                cx.update(|cx| self.block_on_newer(from, to, cx))
            }
            Outcome::Failed => {
                let error = result.get("error").and_then(Value::as_str);
                if let Some(error) = error {
                    tracing::error!("Database upgrade failed: {error}");
                }
                let fallback = error.map(str::to_string);
                let failed = result
                    .get("failedUpgrade")
                    .filter(|v| !v.is_null())
                    .cloned();
                let versions = (number(&result, "fromVersion"), number(&result, "toVersion"));
                self.block_on_failed(
                    failed.as_ref(),
                    fallback,
                    Some(versions),
                    true,
                    Some(true),
                    cx,
                )
                .await
            }
        }
    }

    /// `startDatabaseUpgradeProgressPolling`: the stage, read every 250 ms
    /// until `stop` is set.
    fn poll_progress(&self, stop: Arc<AtomicBool>, cx: &mut gpui::AsyncApp) {
        let flow = self.clone();
        cx.spawn(async move |cx| {
            while !stop.load(Ordering::SeqCst) {
                let backend = cx.update(|cx| flow.session.read(cx).backend.clone());
                let Some(backend) = backend else {
                    return;
                };
                let progress = backend
                    .call(|h| serde_json::to_value(h.database_upgrade().progress()).ok())
                    .await
                    .flatten();
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                if let Some(stage) = progress
                    .as_ref()
                    .and_then(|p| p.get("stage"))
                    .and_then(Value::as_str)
                {
                    let stage = stage.to_string();
                    cx.update(|cx| flow.patch(cx, |s| s.stage = stage));
                }
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
            }
        })
        .detach();
    }

    /// `runBackendDatabaseUpgrade` and `retryDatabaseUpgrade`: the run (or
    /// the retry) with the progress polling around it.
    async fn run(&self, preflight: Option<Value>, retry: bool, cx: &mut gpui::AsyncApp) -> bool {
        cx.update(|cx| self.set_running(preflight.as_ref(), retry, cx));
        let stop = Arc::new(AtomicBool::new(false));
        self.poll_progress(stop.clone(), cx);
        let backend = cx.update(|cx| self.session.read(cx).backend.clone());
        let ran = match backend {
            Some(backend) => backend
                .call_async(move |h| async move {
                    let result = if retry {
                        h.database_upgrade().retry().await
                    } else {
                        h.database_upgrade().run().await
                    };
                    result
                        .map_err(|e| e.to_string())
                        .and_then(|r| serde_json::to_value(r).map_err(|e| e.to_string()))
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into())),
            None => Err("not signed in".into()),
        };
        stop.store(true, Ordering::SeqCst);
        match ran {
            Ok(result) => self.handle_result(result, cx).await,
            Err(error) => {
                tracing::error!("Database upgrade command failed: {error}");
                let versions = preflight
                    .as_ref()
                    .map(|p| (number(p, "fromVersion"), number(p, "toVersion")));
                let base = cx.update(|cx| {
                    t(
                        "service.database_upgrade_service.error.apply_upgrade_failed",
                        cx,
                    )
                    .to_string()
                });
                self.block_on_failed(
                    None,
                    Some(format!("{base} {error}")),
                    versions,
                    true,
                    retry.then_some(true),
                    cx,
                )
                .await
            }
        }
    }

    /// `initializeDatabaseUpgradeFlow`.
    fn initialize(&self, cx: &mut App) {
        let flow = self.clone();
        cx.spawn(async move |cx| {
            let backend = cx.update(|cx| flow.session.read(cx).backend.clone());
            let Some(backend) = backend else {
                return;
            };
            let preflight = backend
                .call_async(|h| async move {
                    let preflight = h
                        .database_upgrade()
                        .preflight()
                        .await
                        .map_err(|e| e.to_string())?;
                    let legacy = serde_json::to_value(h.legacy_migration().status())
                        .map_err(|e| e.to_string())?;
                    Ok::<_, String>((
                        serde_json::to_value(preflight).map_err(|e| e.to_string())?,
                        legacy,
                    ))
                })
                .await;
            let (preflight, legacy) = match preflight {
                Some(Ok(pair)) => pair,
                other => {
                    let error = match other {
                        Some(Err(e)) => e,
                        _ => "runtime stopped".to_string(),
                    };
                    tracing::error!("Database upgrade preflight failed: {error}");
                    flow.block_on_failed(None, Some(error), None, true, None, cx)
                        .await;
                    return;
                }
            };
            match preflight.get("status").and_then(Value::as_str) {
                Some("running") => {
                    flow.run(Some(preflight), false, cx).await;
                }
                Some("finished") => match preflight.get("result").filter(|v| !v.is_null()) {
                    Some(result) => {
                        flow.handle_result(result.clone(), cx).await;
                    }
                    None => {
                        let message = "Finished database upgrade status is missing its result.";
                        tracing::error!("{message}");
                        flow.block_on_failed(None, Some(message.into()), None, true, None, cx)
                            .await;
                    }
                },
                Some("blocked") => {
                    let failed = preflight
                        .get("failedUpgrade")
                        .filter(|v| !v.is_null())
                        .cloned();
                    flow.block_on_failed(failed.as_ref(), None, None, true, None, cx)
                        .await;
                }
                Some("newerSchema") => {
                    let (from, to) = (
                        number(&preflight, "fromVersion"),
                        number(&preflight, "toVersion"),
                    );
                    cx.update(|cx| flow.block_on_newer(from, to, cx));
                }
                _ => {
                    let available = legacy
                        .get("available")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if available {
                        cx.update(|cx| {
                            let detail =
                                t("message.database.migration_found_description", cx).to_string();
                            let (from, to) = (
                                number(&preflight, "fromVersion"),
                                number(&preflight, "toVersion"),
                            );
                            flow.patch(cx, |s| {
                                s.open = true;
                                s.phase = Phase::ConfirmLegacyMigration;
                                s.from_version = from;
                                s.to_version = to;
                                s.detail = detail;
                                s.retryable = false;
                                s.fresh_start_available = false;
                                s.failure_log_path.clear();
                                s.failed_work_db_path.clear();
                            });
                            (flow.ready)(false, cx);
                        });
                        return;
                    }
                    let detected = legacy
                        .get("detected")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let reason = string(&legacy, "reason");
                    if detected && !reason.is_empty() {
                        // The web's `alert`: a notice the run does not wait on.
                        cx.update(|cx| {
                            let _ = flow.handle.update(cx, |_, window, cx| {
                                let title = t("message.database.migration_found_title", cx);
                                let close = t("common.actions.close", cx);
                                confirm(
                                    Confirm {
                                        title: title.to_string(),
                                        description: reason,
                                        confirm_text: close.to_string(),
                                        cancel_text: close.to_string(),
                                        destructive: false,
                                    },
                                    |_, _, _| {},
                                    window,
                                    cx,
                                );
                            });
                        });
                    }
                    flow.run(Some(preflight), false, cx).await;
                }
            }
        })
        .detach();
    }

    /// `skipLegacyDatabaseMigration`.
    fn skip_migration(&self, cx: &mut App) {
        let (from, to) = {
            let s = &self.dialog.read(cx).state;
            (s.from_version, s.to_version)
        };
        let preflight = serde_json::json!({
            "status": "upgradeRequired",
            "fromVersion": from,
            "toVersion": to,
            "repairPending": false,
        });
        let flow = self.clone();
        cx.spawn(async move |cx| {
            flow.run(Some(preflight), false, cx).await;
        })
        .detach();
    }

    /// `retryDatabaseUpgrade`.
    fn retry(&self, cx: &mut App) {
        let (from, to) = {
            let s = &self.dialog.read(cx).state;
            (s.from_version, s.to_version)
        };
        let preflight = serde_json::json!({
            "status": "upgradeRequired",
            "fromVersion": from,
            "toVersion": to,
            "repairPending": false,
        });
        let flow = self.clone();
        cx.spawn(async move |cx| {
            flow.run(Some(preflight), true, cx).await;
        })
        .detach();
    }

    /// `confirmLegacyDatabaseMigration`: the legacy VRCX process check (the
    /// confirm forces it, the other button checks again), then the request,
    /// which restarts the app when the runtime says so.
    fn confirm_legacy_migration(&self, cx: &mut App) {
        self.dialog.update(cx, |d, cx| {
            d.legacy_choice_pending = true;
            cx.notify();
        });
        self.check_legacy_process(cx);
    }

    fn check_legacy_process(&self, cx: &mut App) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let flow = self.clone();
        cx.spawn(async move |cx| {
            let running = backend
                .call(|h| h.legacy_migration().is_legacy_vrcx_running())
                .await;
            cx.update(|cx| match running {
                Some(false) => flow.request_legacy_migration(false, cx),
                Some(true) => {
                    let again = flow.clone();
                    let force = flow.clone();
                    let _ = flow.handle.update(cx, |_, window, cx| {
                        let prefix = "message.database";
                        confirm(
                            Confirm {
                                title: t(&format!("{prefix}.legacy_vrcx_running_title"), cx)
                                    .to_string(),
                                description: t(
                                    &format!("{prefix}.legacy_vrcx_running_description"),
                                    cx,
                                )
                                .to_string(),
                                confirm_text: t(
                                    &format!("{prefix}.legacy_vrcx_force_migration"),
                                    cx,
                                )
                                .to_string(),
                                cancel_text: t(&format!("{prefix}.legacy_vrcx_check_again"), cx)
                                    .to_string(),
                                destructive: true,
                            },
                            move |ok, _, cx| {
                                if ok {
                                    force.request_legacy_migration(true, cx);
                                } else {
                                    again.check_legacy_process(cx);
                                }
                            },
                            window,
                            cx,
                        );
                    });
                }
                None => flow.legacy_failed(String::new(), cx),
            });
        })
        .detach();
    }

    /// The failure of the legacy request: back to the choice with the reason.
    fn legacy_failed(&self, error: String, cx: &mut App) {
        let mut detail = t(
            "service.database_upgrade_service.error.legacy_migration_restart_failed",
            cx,
        )
        .to_string();
        if !error.is_empty() {
            detail = format!("{detail} {error}");
        }
        self.dialog.update(cx, |d, cx| {
            d.legacy_choice_pending = false;
            cx.notify();
        });
        self.patch(cx, |s| {
            s.open = true;
            s.phase = Phase::ConfirmLegacyMigration;
            s.stage.clear();
            s.detail = detail;
            s.retryable = false;
        });
    }

    /// `appRequestLegacyMigration(allow)`.
    fn request_legacy_migration(&self, allow_running: bool, cx: &mut App) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let requesting = t(
            "service.database_upgrade_service.action.requesting_legacy_migration",
            cx,
        )
        .to_string();
        self.patch(cx, |s| {
            s.open = true;
            s.phase = Phase::Running;
            s.stage = "prepareLegacySnapshot".into();
            s.detail = requesting;
            s.retryable = false;
            s.fresh_start_available = false;
            s.failure_log_path.clear();
            s.failed_work_db_path.clear();
        });
        let stop = Arc::new(AtomicBool::new(false));
        let flow = self.clone();
        cx.spawn(async move |cx| {
            flow.poll_progress(stop.clone(), cx);
            let result = backend
                .call_async(move |h| async move {
                    h.legacy_migration()
                        .request(
                            LegacyMigrationRequestMode::Configured,
                            allow_running,
                            Arc::new(NoteLegacyLifecycle),
                        )
                        .await
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            stop.store(true, Ordering::SeqCst);
            match result {
                Ok(true) => cx.update(|cx| {
                    flow.patch(cx, |s| {
                        s.phase = Phase::Restarting;
                        s.stage = "finalizeLegacyMigration".into();
                    });
                    cx.restart();
                }),
                Ok(false) => cx.update(|cx| flow.legacy_failed(String::new(), cx)),
                Err(error) => {
                    tracing::error!("Legacy migration request failed: {error}");
                    let log = flow.failure_log_path(cx).await;
                    cx.update(|cx| {
                        flow.patch(cx, |s| s.failure_log_path = log);
                        flow.legacy_failed(error, cx);
                    })
                }
            }
        })
        .detach();
    }

    /// `startFreshDatabaseAfterUpgradeFailure`: behind a confirm; archives the
    /// old database, then restarts.
    fn start_fresh(&self, cx: &mut App) {
        let before = self.dialog.read(cx).state.clone();
        if !before.fresh_start_available {
            return;
        }
        let options = Confirm {
            title: t("message.database.fresh_start_confirm_title", cx).to_string(),
            description: t("message.database.fresh_start_confirm_description", cx).to_string(),
            confirm_text: t("message.database.use_new_database", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: true,
        };
        let flow = self.clone();
        let _ = self.handle.update(cx, move |_, window, cx| {
            confirm(
                options,
                move |ok, _, cx| {
                    if ok {
                        flow.start_fresh_confirmed(before, cx);
                    }
                },
                window,
                cx,
            );
        });
    }

    fn start_fresh_confirmed(&self, before: UpgradeState, cx: &mut App) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let restarting = t("message.database.fresh_start_restarting", cx).to_string();
        self.patch(cx, |s| {
            s.open = true;
            s.phase = Phase::Restarting;
            s.detail = restarting;
            s.retryable = false;
            s.fresh_start_available = false;
        });
        let flow = self.clone();
        cx.spawn(async move |cx| {
            let lifecycle = Arc::new(NoteLifecycle::default());
            let result = backend
                .call_async({
                    let lifecycle = lifecycle.clone();
                    move |h| async move {
                        h.database_upgrade()
                            .start_fresh(lifecycle)
                            .await
                            .map_err(|e| e.to_string())
                    }
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            cx.update(|cx| match result {
                Ok(_) => cx.restart(),
                Err(error) => {
                    tracing::error!("Fresh database recovery failed: {error}");
                    let detail =
                        format!("{} {error}", t("message.database.fresh_start_failed", cx));
                    flow.patch(cx, |s| {
                        *s = UpgradeState {
                            open: true,
                            detail,
                            ..before
                        };
                    });
                }
            });
        })
        .detach();
    }

    /// `updateAppForNewerDatabase`: this build does not check for updates,
    /// so the releases page opens.
    fn update_for_newer_database(&self, cx: &mut App) {
        self.dialog.update(cx, |d, cx| {
            d.updating = true;
            d.update_notice.clear();
            cx.notify();
        });
        cx.open_url(RELEASES_URL);
        let notice = t("message.database.update_opened_download_page", cx).to_string();
        self.dialog.update(cx, |d, cx| {
            d.updating = false;
            d.update_notice = notice;
            cx.notify();
        });
    }

    /// `openDatabaseUpgradeFailureLogFolder`: the folder holding the log.
    fn open_failure_log_folder(&self, cx: &mut App) {
        let path = self.dialog.read(cx).state.failure_log_path.clone();
        let folder = std::path::Path::new(&path)
            .parent()
            .map(std::path::Path::to_path_buf);
        match folder.filter(|f| !f.as_os_str().is_empty()) {
            Some(folder) => cx.reveal_path(&folder),
            None => toast(
                vrcx_0_native_kit::panels::ToastKind::Error,
                t("message.database.failure_record_hint", cx),
                cx,
            ),
        }
    }
}

// ------------------------------------------------------------------ Render

/// `IndeterminateProgress`: a track with a primary bar running along it.
fn indeterminate_progress(id: &'static str, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .relative()
        .w_full()
        .h(px(4.))
        .rounded_full()
        .overflow_hidden()
        .bg(p.alpha("primary", 20.))
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(relative(0.4))
                .rounded_full()
                .bg(p.get("primary"))
                .with_animation(
                    id,
                    Animation::new(Duration::from_millis(1500)).repeat(),
                    |el, delta| el.left(relative(-0.4 + delta * 1.4)),
                ),
        )
        .into_any_element()
}

fn code_block(value: &str, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .w_full()
        .rounded(vrcx_0_native_kit::theme::radius_sm())
        .bg(p.get("muted"))
        .px(px(8.))
        .py(px(6.))
        .text_size(px(text::XS))
        .child(SharedString::from(value.to_string()))
        .into_any_element()
}

impl DatabaseUpgradeDialog {
    /// `DatabaseUpgradeFailureView`.
    fn failure_view(&self, flow: &Flow, cx: &App) -> AnyElement {
        let p = theme(cx).palette().clone();
        let s = &self.state;
        let label = |key: &str, cx: &App| {
            div()
                .text_size(px(text::XS))
                .text_color(p.get("muted-foreground"))
                .child(t(key, cx))
        };
        let log_flow = flow.clone();
        let issue = Button::new(
            "db-upgrade-issue",
            t("message.database.create_github_issue", cx),
        )
        .variant(ButtonVariant::Outline)
        .size(ButtonSize::Sm)
        .on_click(|_, _, cx| cx.open_url(ISSUE_URL));
        let folder = Button::new(
            "db-upgrade-log-folder",
            t("message.database.open_failure_log_folder", cx),
        )
        .variant(ButtonVariant::Outline)
        .size(ButtonSize::Sm)
        .on_click(move |_, _, cx| log_flow.open_failure_log_folder(cx));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .rounded(radius_md())
            .border_1()
            .border_color(p.get("border"))
            .p(px(12.))
            .text_size(px(text::SM))
            .when(!s.failure_reason.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(label("message.database.failure_reason", cx))
                        .child(SharedString::from(s.failure_reason.clone())),
                )
            })
            .when(!s.failed_work_db_path.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(label("message.database.preserved_work_database", cx))
                        .child(code_block(&s.failed_work_db_path, cx))
                        .child(label("message.database.database_upload_warning", cx)),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .border_t_1()
                    .border_color(p.get("border"))
                    .pt(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(label("message.database.failure_record", cx))
                            .when(!s.failure_log_path.is_empty(), |el| {
                                el.child(code_block(&s.failure_log_path, cx))
                            })
                            .child(label("message.database.failure_record_hint", cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .child(folder)
                            .child(issue),
                    ),
            )
            .into_any_element()
    }

    fn footer_button(&self, flow: &Flow, action: FooterAction, cx: &App) -> AnyElement {
        let pending = self.legacy_choice_pending;
        let updating = self.updating;
        let flow = flow.clone();
        match action {
            FooterAction::SkipMigration => {
                Button::new("db-upgrade-skip", t("message.database.migration_skip", cx))
                    .variant(ButtonVariant::Outline)
                    .disabled(pending)
                    .on_click(move |_, _, cx| {
                        flow.dialog.update(cx, |d, cx| {
                            d.legacy_choice_pending = true;
                            cx.notify();
                        });
                        flow.skip_migration(cx);
                    })
                    .into_any_element()
            }
            FooterAction::MigrateAndRestart => Button::new(
                "db-upgrade-migrate",
                t("dialog.system.action.migrate_and_restart", cx),
            )
            .disabled(pending)
            .on_click(move |_, _, cx| flow.confirm_legacy_migration(cx))
            .into_any_element(),
            FooterAction::UseNewDatabaseGhost => Button::new(
                "db-upgrade-fresh-ghost",
                t("message.database.use_new_database", cx),
            )
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .disabled(updating)
            .on_click(move |_, _, cx| flow.start_fresh(cx))
            .into_any_element(),
            FooterAction::ContactDiscord => Button::new(
                "db-upgrade-discord",
                t("message.database.contact_discord", cx),
            )
            .variant(ButtonVariant::Outline)
            .on_click(|_, _, cx| cx.open_url(DISCORD_URL))
            .into_any_element(),
            FooterAction::UpdateToLatest => Button::new(
                "db-upgrade-update",
                if updating {
                    t("message.database.updating_to_latest", cx)
                } else {
                    t("message.database.update_to_latest", cx)
                },
            )
            .disabled(updating)
            .on_click(move |_, _, cx| flow.update_for_newer_database(cx))
            .into_any_element(),
            FooterAction::UseNewDatabase => Button::new(
                "db-upgrade-fresh",
                t("message.database.use_new_database", cx),
            )
            .variant(ButtonVariant::Destructive)
            .on_click(move |_, _, cx| flow.start_fresh(cx))
            .into_any_element(),
            FooterAction::Retry => Button::new("db-upgrade-retry", t("common.action.retry", cx))
                .on_click(move |_, _, cx| flow.retry(cx))
                .into_any_element(),
            FooterAction::RestartApp => {
                Button::new("db-upgrade-restart", t("message.database.restart_app", cx))
                    .on_click(|_, _, cx| cx.restart())
                    .into_any_element()
            }
            FooterAction::Close => Button::new("db-upgrade-close", t("common.actions.close", cx))
                .variant(ButtonVariant::Outline)
                .disabled(self.state.is_busy())
                .on_click(move |_, window, cx| {
                    flow.patch(cx, |s| s.open = false);
                    host::close(DIALOG, window, cx);
                })
                .into_any_element(),
        }
    }
}

impl Render for DatabaseUpgradeDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let s = self.state.clone();
        let is_alert = s.is_error() || s.is_newer_schema();
        let Some(flow) = self.flow.clone() else {
            return div().into_any_element();
        };

        let title = div()
            .flex()
            .items_start()
            .gap(px(8.))
            .text_size(px(text::BASE))
            .font_weight(FontWeight::MEDIUM)
            .when(is_alert, |el| {
                el.child(
                    div()
                        .mt(px(1.))
                        .child(icon("triangle-alert", 18., p.get("destructive"))),
                )
            })
            .child(t(title_key(s.phase), cx));
        let description = if s.is_busy() {
            t("message.database.upgrade_keep_open", cx).to_string()
        } else {
            s.detail.clone()
        };
        let reveal = self
            .busy_since
            .is_some_and(|at| at.elapsed() >= STAGE_DETAIL_REVEAL);
        let progress = s.is_busy().then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(indeterminate_progress("db-upgrade-progress", cx))
                .child(
                    div()
                        .h(px(16.))
                        .text_size(px(text::XS))
                        .text_color(p.get("muted-foreground"))
                        .when(reveal, |el| {
                            el.children(stage_key(&s.stage).map(|key| t(key, cx)))
                        }),
                )
        });
        let footer = div().flex().flex_wrap().justify_end().gap(px(8.)).children(
            footer_actions(&s)
                .into_iter()
                .map(|a| self.footer_button(&flow, a, cx)),
        );

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(title)
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .text_color(if is_alert {
                                p.get("foreground")
                            } else {
                                p.get("muted-foreground")
                            })
                            .child(SharedString::from(description)),
                    )
                    .when(
                        s.is_newer_schema() && !self.update_notice.is_empty(),
                        |el| {
                            el.child(
                                div()
                                    .text_size(px(text::SM))
                                    .text_color(p.get("muted-foreground"))
                                    .child(SharedString::from(self.update_notice.clone())),
                            )
                        },
                    ),
            )
            .children(progress)
            .when(s.shows_failure_view(), |el| {
                el.child(self.failure_view(&flow, cx))
            })
            .child(footer)
            .into_any_element()
    }
}

struct MaintenanceDialog;

impl Render for MaintenanceDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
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
                            .line_height(px(16.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(t("message.database.maintenance_in_progress_title", cx)),
                    )
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .text_color(p.get("muted-foreground"))
                            .child(t(
                                "message.database.maintenance_in_progress_description",
                                cx,
                            )),
                    ),
            )
            .child(indeterminate_progress("db-maintenance-progress", cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state(phase: Phase) -> UpgradeState {
        UpgradeState {
            phase,
            ..Default::default()
        }
    }

    #[test]
    fn titles_follow_the_phase() {
        assert_eq!(
            title_key(Phase::ConfirmLegacyMigration),
            "message.database.migration_found_title"
        );
        assert_eq!(
            title_key(Phase::Restarting),
            "message.database.migration_restarting_title"
        );
        assert_eq!(
            title_key(Phase::Error),
            "message.database.upgrade_failed_title"
        );
        assert_eq!(
            title_key(Phase::NewerSchema),
            "message.database.newer_schema_title"
        );
        assert_eq!(
            title_key(Phase::Running),
            "message.database.upgrade_in_progress_title"
        );
        assert_eq!(
            title_key(Phase::Completed),
            "message.database.upgrade_in_progress_title"
        );
    }

    #[test]
    fn every_backend_stage_has_a_name() {
        for stage in [
            "preflight",
            "prepareLegacySnapshot",
            "prepareLegacyConfiguration",
            "finalizeLegacyMigration",
            "initializeSchema",
            "createWorkCopy",
            "legacySchemaMigration",
            "legacyPerformanceIndexes",
            "globalPerformanceIndexes",
            "notificationPerformanceIndexes",
            "schemaMigrations",
            "optimize",
            "writeVersion",
            "commit",
            "repairData",
        ] {
            assert!(stage_key(stage).is_some(), "{stage}");
        }
        assert_eq!(stage_key("copying"), None);
        assert_eq!(stage_key(""), None);
    }

    #[test]
    fn a_failure_without_a_way_forward_offers_a_restart() {
        let mut s = state(Phase::Error);
        assert_eq!(footer_actions(&s), [FooterAction::RestartApp]);
        assert!(!s.is_blocking_failure());
        s.retryable = true;
        s.fresh_start_available = true;
        assert_eq!(
            footer_actions(&s),
            [FooterAction::UseNewDatabase, FooterAction::Retry]
        );
        assert!(s.is_blocking_failure());
    }

    #[test]
    fn the_failure_record_shows_beside_the_migration_choice() {
        let mut s = state(Phase::ConfirmLegacyMigration);
        assert!(!s.shows_failure_view());
        s.failure_log_path = "C:/logs/upgrade.log".into();
        assert!(s.shows_failure_view());
        assert_eq!(
            footer_actions(&s),
            [FooterAction::SkipMigration, FooterAction::MigrateAndRestart]
        );
    }

    #[test]
    fn a_newer_database_leads_with_updating_and_keeps_a_fresh_start_secondary() {
        let s = state(Phase::NewerSchema);
        assert_eq!(
            footer_actions(&s),
            [
                FooterAction::UseNewDatabaseGhost,
                FooterAction::ContactDiscord,
                FooterAction::UpdateToLatest
            ]
        );
        assert!(s.is_blocking_failure());
        assert!(!s.is_busy());
    }

    #[test]
    fn a_running_upgrade_is_busy_and_blocks_closing() {
        assert!(state(Phase::Running).is_busy());
        assert!(state(Phase::Restarting).is_busy());
        assert!(!state(Phase::Completed).is_busy());
        assert_eq!(
            footer_actions(&state(Phase::Running)),
            [FooterAction::Close]
        );
    }

    #[test]
    fn run_results_pick_the_branch() {
        assert_eq!(
            outcome_of(&json!({"status": "current"})),
            Outcome::Ready { upgraded: false }
        );
        assert_eq!(
            outcome_of(&json!({"status": "upgraded"})),
            Outcome::Ready { upgraded: true }
        );
        assert_eq!(
            outcome_of(&json!({"status": "newerSchema"})),
            Outcome::NewerSchema
        );
        assert_eq!(outcome_of(&json!({"status": "failed"})), Outcome::Failed);
        assert_eq!(outcome_of(&json!({})), Outcome::Failed);
    }

    #[test]
    fn the_dialog_shows_for_a_needed_or_running_upgrade_or_a_repair() {
        assert!(preflight_shows_progress(
            &json!({"status": "upgradeRequired"}),
            false
        ));
        assert!(preflight_shows_progress(
            &json!({"status": "running"}),
            false
        ));
        assert!(preflight_shows_progress(
            &json!({"status": "current", "repairPending": true}),
            false
        ));
        assert!(!preflight_shows_progress(
            &json!({"status": "current"}),
            false
        ));
        assert!(preflight_shows_progress(
            &json!({"status": "current"}),
            true
        ));
    }
}
