//! The Advanced tab (`SettingsAdvancedTab.tsx`, `AdvancedTroubleshootingGroup`,
//! `GameLogImportField`, `BrowseHistoryRetentionField`,
//! `DeepLinkRegistrationField`, `useSettingsAdvancedTabState` and the
//! advanced part of `useSettingsMaintenanceActions`), plus the dialogs the
//! tab opens: `PurgeConfirmDialog`, `GameLogImportDialog` and the data folder
//! migration dialog (`dialogs/settings_*.rs`).
//!
//! Switches and the avatar cleanup select go through [`Prefs`] in the TSX's
//! config keys; the game log and feed history switches also call the runtime
//! (`appGameLogPersistenceSetDisabled`, `appFeedPersistenceSetDisabled`)
//! behind the TSX's confirms. Everything else runs through
//! `advanced_ops.rs`. Purge, clean up old data, change/restore folder and the
//! legacy VRCX import only start from their buttons, behind the TSX confirms.

use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, AnyView, App, Context, Entity, FontWeight, PathPromptOptions,
    SharedString, Window,
};
use serde_json::Value;
use vrcx_0_native_kit::code::CodeBlock;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::extras::MONO;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::overlay::{Align, DropdownMenu, MenuItem};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, theme};

use super::advanced_ops as ops;
use super::fields::{
    card, section_heading, select_row, switch_row, switch_row_with, tab_page, Row,
};
use super::state::Prefs;
use super::TabEnv;
use crate::dialogs::{settings_data_dir_migration, settings_gamelog_import, settings_purge};
use crate::entity::actions::toast;
use crate::entity::modal::{confirm, Confirm};
use crate::revisions::{Seen, Topic, Visit};
use crate::session::Session;

pub fn view(env: &TabEnv, _window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| AdvancedTab::new(env.clone(), cx)).into()
}

const UI: &str = "view.settings.advanced.advanced_ui";
const ADV: &str = "view.settings.advanced.advanced";
const CLEANUP: &str = "view.settings.advanced.advanced.database_cleanup";
const BEHAVIOR: &str = "view.settings.advanced.advanced_ui.behavior";
const GAME_LOG: &str = "view.settings.advanced.advanced_ui.import_recovery.game_log";

/// `AVATAR_AUTO_CLEANUP_OPTIONS`.
const AVATAR_CLEANUP: [&str; 5] = ["Off", "30", "90", "180", "365"];
/// `RETENTION_OPTIONS` of `BrowseHistoryRetentionField`.
const RETENTION: [i64; 6] = [-1, 7, 30, 90, 365, 0];

/// `sqliteTableSizeRows`: the key of the table sizes and its label.
const TABLE_ROWS: [(&str, &str); 12] = [
    ("gps", "gps"),
    ("status", "status"),
    ("bio", "bio"),
    ("avatar", "avatar"),
    ("onlineOffline", "online_offline"),
    ("friendLogHistory", "friend_log_history"),
    ("notification", "notification"),
    ("location", "location"),
    ("joinLeave", "join_leave"),
    ("portalSpawn", "portal_spawn"),
    ("videoPlay", "video_play"),
    ("event", "event"),
];

/// `DiagnosticAction`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Diagnostic {
    Config,
    Online,
    Tables,
}

/// Whether the native exe registers and handles `vrcx-0://` deep links.
const NATIVE_HANDLES_DEEP_LINKS: bool = false;

struct AdvancedTab {
    env: TabEnv,
    prefs: Prefs,
    /// `appDataDirState`.
    data_dir: Option<Value>,
    /// `sqliteTableSizes` (empty until refreshed).
    table_sizes: Option<Value>,
    /// The account `table_sizes` was read for.
    table_sizes_user: String,
    /// The data folder, retention and deep link also change outside the page.
    visit: Visit,
    /// The old data folder was cleaned up from the startup toast.
    data_dir_seen: Seen,
    /// `onlineVisitCount` and `activeInstanceCount`.
    online_visits: Option<i64>,
    active_instances: Option<i64>,
    /// `configTreeData` (empty until refreshed).
    config: Option<Value>,
    /// `pendingAction`.
    pending: Option<Diagnostic>,
    /// How many of the online-stats requests are still out.
    online_requests: u8,
    /// `retentionDays` of the browse history field (hidden until loaded).
    retention: Option<i64>,
    /// `registered` of the deep link field (hidden until known).
    deep_link: Option<bool>,
    deep_link_repairing: bool,
    /// `selecting` of `GameLogImportField`.
    selecting: bool,
}

impl AdvancedTab {
    fn new(env: TabEnv, cx: &mut Context<Self>) -> Self {
        env.watch(cx);
        let prefs = env.prefs.clone();
        let tab = Self {
            env,
            prefs,
            data_dir: None,
            table_sizes: None,
            table_sizes_user: String::new(),
            visit: Visit::new(Duration::from_secs(60)),
            data_dir_seen: Seen::new(Topic::ToolsStatus),
            online_visits: None,
            active_instances: None,
            config: None,
            pending: None,
            online_requests: 0,
            retention: None,
            deep_link: None,
            deep_link_repairing: false,
            selecting: false,
        };
        // The loaders read the tab, which can't happen while it is still
        // being built, so they run right after.
        let this = cx.entity();
        cx.defer(move |cx| {
            Self::refresh_data_dir(&this, |_, _| {}, cx);
            Self::load_retention(&this, cx);
            Self::load_deep_link(&this, cx);
        });
        tab
    }

    fn session(this: &Entity<Self>, cx: &App) -> Entity<Session> {
        this.read(cx).env.session.clone()
    }

    // ------------------------------------------------------------ Loads

    /// `refreshAppDataDirState`: then `then` with the state (errors toast).
    fn refresh_data_dir(
        this: &Entity<Self>,
        then: impl FnOnce(Option<Value>, &mut App) + 'static,
        cx: &mut App,
    ) {
        let session = Self::session(this, cx);
        let this = this.clone();
        ops::call(
            &session,
            ops::data_dir_state,
            move |result, cx| match result {
                Ok(state) => {
                    this.update(cx, |t, cx| {
                        t.data_dir = Some(state.clone());
                        cx.notify();
                    });
                    then(Some(state), cx);
                }
                Err(error) => {
                    toast(ToastKind::Error, error, cx);
                    then(None, cx);
                }
            },
            cx,
        );
    }

    /// `appBrowseHistoryRetentionDaysGet`.
    fn load_retention(this: &Entity<Self>, cx: &mut App) {
        let session = Self::session(this, cx);
        let this = this.clone();
        ops::call(
            &session,
            ops::retention_get,
            move |result, cx| {
                if let Ok(days) = result {
                    this.update(cx, |t, cx| {
                        t.retention = Some(days);
                        cx.notify();
                    });
                }
            },
            cx,
        );
    }

    /// `appDeepLinkRegistrationStatus`.
    fn load_deep_link(this: &Entity<Self>, cx: &mut App) {
        let this = this.clone();
        cx.spawn(async move |cx| {
            let status = cx
                .background_executor()
                .spawn(async { ops::deep_link_status() })
                .await;
            cx.update(|cx| {
                this.update(cx, |t, cx| {
                    t.deep_link = status;
                    cx.notify();
                });
            });
        })
        .detach();
    }

    // ---------------------------------------------------------- Actions

    /// `changeRetention`.
    fn change_retention(this: &Entity<Self>, days: i64, cx: &mut App) {
        let previous = this.read(cx).retention;
        this.update(cx, |t, cx| {
            t.retention = Some(days);
            cx.notify();
        });
        let session = Self::session(this, cx);
        let this = this.clone();
        ops::call(
            &session,
            move |host| ops::retention_set(host, days),
            move |result, cx| {
                if result.is_err() {
                    this.update(cx, |t, cx| {
                        t.retention = previous;
                        cx.notify();
                    });
                    toast(
                        ToastKind::Error,
                        t("browse_history.retention.update_failed", cx),
                        cx,
                    );
                }
            },
            cx,
        );
    }

    /// `repairRegistration`.
    fn repair_deep_link(this: &Entity<Self>, cx: &mut App) {
        this.update(cx, |t, cx| {
            t.deep_link_repairing = true;
            cx.notify();
        });
        let this = this.clone();
        cx.spawn(async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async { ops::deep_link_repair() })
                .await;
            cx.update(|cx| {
                this.update(cx, |t, cx| {
                    t.deep_link_repairing = false;
                    if let Ok(Some(status)) = &result {
                        t.deep_link = Some(*status);
                    }
                    cx.notify();
                });
                match result {
                    Ok(Some(true)) => toast(
                        ToastKind::Success,
                        t(&format!("{BEHAVIOR}.deep_link_repair_success"), cx),
                        cx,
                    ),
                    Ok(_) => toast(
                        ToastKind::Error,
                        t(&format!("{BEHAVIOR}.deep_link_repair_failed"), cx),
                        cx,
                    ),
                    Err(error) => toast(ToastKind::Error, error, cx),
                }
            });
        })
        .detach();
    }

    /// `handleGameLogDisabledChange`.
    fn set_game_log_disabled(
        this: &Entity<Self>,
        disabled: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let session = Self::session(this, cx);
        if session.read(cx).game_running {
            toast(
                ToastKind::Error,
                t("message.gamelog.vrchat_must_be_closed", cx),
                cx,
            );
            return;
        }
        Self::set_persistence_disabled(
            this,
            disabled,
            "gameLogDisabled",
            "confirm.disable_gamelog",
            ops::game_log_disabled_set,
            window,
            cx,
        );
    }

    /// `handleFeedPersistenceDisabledChange`.
    fn set_feed_persistence_disabled(
        this: &Entity<Self>,
        disabled: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        Self::set_persistence_disabled(
            this,
            disabled,
            "feedPersistenceDisabled",
            "confirm.disable_feed_persistence",
            ops::feed_persistence_disabled_set,
            window,
            cx,
        );
    }

    /// Turns a history store off (behind a confirm) or back on: the runtime
    /// call, then the `key` pref once it succeeded.
    fn set_persistence_disabled(
        this: &Entity<Self>,
        disabled: bool,
        key: &'static str,
        confirm_key: &str,
        set: fn(&ops::Host, bool) -> Result<(), String>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let session = Self::session(this, cx);
        let prefs = this.read(cx).prefs.clone();
        let apply = move |cx: &mut App| {
            ops::call(
                &session,
                move |host| set(host, disabled),
                move |result, cx| match result {
                    Ok(()) => prefs.set_bool(key, disabled, cx),
                    Err(error) => toast(ToastKind::Error, error, cx),
                },
                cx,
            );
        };
        if disabled {
            confirm(
                Confirm {
                    title: t("confirm.title", cx).to_string(),
                    description: t(confirm_key, cx).to_string(),
                    ..Default::default()
                },
                move |ok, _, cx| {
                    if ok {
                        apply(cx);
                    }
                },
                window,
                cx,
            );
        } else {
            apply(cx);
        }
    }

    /// `openAppDataDirSelector` ("Change folder").
    fn open_data_dir_selector(this: &Entity<Self>, window: &mut Window, cx: &mut App) {
        let session = Self::session(this, cx);
        let handle = window.window_handle();
        let owner = this.clone();
        Self::refresh_data_dir(
            this,
            move |state, cx| {
                let Some(state) = state else {
                    return;
                };
                if cli_override_blocked(&state, cx) {
                    return;
                }
                let receiver = cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: None,
                });
                cx.spawn(async move |cx| {
                    let path = match receiver.await {
                        Ok(Ok(Some(paths))) => paths
                            .first()
                            .map(|p| p.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        Ok(Err(error)) => {
                            cx.update(|cx| toast(ToastKind::Error, error.to_string(), cx));
                            return;
                        }
                        _ => return,
                    };
                    if path.is_empty() {
                        return;
                    }
                    cx.update(|cx| Self::plan_migration(owner, session, handle, path, cx));
                })
                .detach();
            },
            cx,
        );
    }

    /// `resetAppDataDir` ("Restore default").
    fn reset_data_dir(this: &Entity<Self>, window: &mut Window, cx: &mut App) {
        let session = Self::session(this, cx);
        let handle = window.window_handle();
        let owner = this.clone();
        Self::refresh_data_dir(
            this,
            move |state, cx| {
                let Some(state) = state else {
                    return;
                };
                if cli_override_blocked(&state, cx) {
                    return;
                }
                let default_dir = state
                    .get("defaultDir")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                Self::plan_migration(owner, session, handle, default_dir, cx);
            },
            cx,
        );
    }

    /// `planDataDirMigration`, then the migration dialog.
    fn plan_migration(
        this: Entity<Self>,
        session: Entity<Session>,
        handle: gpui::AnyWindowHandle,
        path: String,
        cx: &mut App,
    ) {
        let dialog_session = session.clone();
        ops::call(
            &session,
            move |host| ops::data_dir_plan(host, path),
            move |result, cx| match result {
                Ok(plan) => {
                    let _ = handle.update(cx, |_, window, cx| {
                        settings_data_dir_migration::open_then(
                            &dialog_session,
                            &plan,
                            move |cx| Self::refresh_data_dir(&this, |_, _| {}, cx),
                            window,
                            cx,
                        )
                    });
                }
                Err(error) => toast(ToastKind::Error, error, cx),
            },
            cx,
        );
    }

    /// `cleanupAppDataDir`.
    fn cleanup_data_dir(this: &Entity<Self>, window: &mut Window, cx: &mut App) {
        let session = Self::session(this, cx);
        let handle = window.window_handle();
        let owner = this.clone();
        Self::refresh_data_dir(
            this,
            move |state, cx| {
                let Some(pending) = state.and_then(|s| s.get("cleanupPending").cloned()) else {
                    return;
                };
                if pending.is_null() {
                    return;
                }
                let path = pending
                    .get("oldDir")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let size = settings_data_dir_migration::format_bytes(
                    pending.get("bytes").and_then(Value::as_u64).unwrap_or(0),
                );
                let _ = handle.update(cx, |_, window, cx| {
                    confirm(
                        Confirm {
                            details: String::new(),
                            title: t("data_dir_migration.cleanup.confirm_title", cx).to_string(),
                            description: t_with(
                                "data_dir_migration.cleanup.confirm_description",
                                &[("path", path), ("size", size)],
                                cx,
                            )
                            .to_string(),
                            confirm_text: t("data_dir_migration.cleanup.action", cx).to_string(),
                            cancel_text: t("common.actions.cancel", cx).to_string(),
                            destructive: true,
                        },
                        move |ok, _, cx| {
                            if !ok {
                                return;
                            }
                            let this_done = owner.clone();
                            ops::call(
                                &session,
                                ops::data_dir_cleanup,
                                move |result, cx| match result {
                                    Ok(()) => {
                                        Self::refresh_data_dir(&this_done, |_, _| {}, cx);
                                        toast(
                                            ToastKind::Success,
                                            t("data_dir_migration.cleanup.completed", cx),
                                            cx,
                                        );
                                    }
                                    Err(error) => toast(ToastKind::Error, error, cx),
                                },
                                cx,
                            );
                        },
                        window,
                        cx,
                    );
                });
            },
            cx,
        );
    }

    /// `dismissAppDataDirCleanup`.
    fn dismiss_data_dir_cleanup(this: &Entity<Self>, cx: &mut App) {
        let session = Self::session(this, cx);
        let this = this.clone();
        ops::call(
            &session,
            ops::data_dir_dismiss_cleanup,
            move |result, cx| match result {
                Ok(()) => {
                    Self::refresh_data_dir(&this, |_, _| {}, cx);
                    toast(
                        ToastKind::Success,
                        t("data_dir_migration.cleanup.dismissed", cx),
                        cx,
                    );
                }
                Err(error) => toast(ToastKind::Error, error, cx),
            },
            cx,
        );
    }

    /// `refreshSqliteTableSizes`.
    fn refresh_table_sizes(this: &Entity<Self>, cx: &mut App) {
        if this.read(cx).pending.is_some() {
            return;
        }
        this.update(cx, |t, cx| {
            t.pending = Some(Diagnostic::Tables);
            cx.notify();
        });
        let session = Self::session(this, cx);
        let user_id = session.read(cx).user_id.to_string();
        let this = this.clone();
        let asked = user_id.clone();
        ops::call(
            &session,
            move |host| ops::table_sizes(host, user_id),
            move |result, cx| {
                this.update(cx, |t, cx| {
                    t.pending = None;
                    if let Ok(sizes) = &result {
                        // Another account's counts are dropped in `render`.
                        t.table_sizes = Some(sizes.clone());
                        t.table_sizes_user = asked;
                    }
                    cx.notify();
                });
                if let Err(error) = result {
                    toast(ToastKind::Error, error, cx);
                }
            },
            cx,
        );
    }

    /// `refreshOnlineStats`: the online user count and the instance count.
    fn refresh_online(this: &Entity<Self>, cx: &mut App) {
        if this.read(cx).pending.is_some() {
            return;
        }
        this.update(cx, |t, cx| {
            t.pending = Some(Diagnostic::Online);
            t.online_requests = 2;
            cx.notify();
        });
        let session = Self::session(this, cx);
        let finish = |this: &Entity<Self>, cx: &mut App| {
            this.update(cx, |t, cx| {
                t.online_requests = t.online_requests.saturating_sub(1);
                if t.online_requests == 0 {
                    t.pending = None;
                }
                cx.notify();
            });
        };
        let visits_this = this.clone();
        ops::call_async(
            &session,
            ops::online_visits,
            move |result, cx| {
                match result {
                    Ok(count) => {
                        visits_this.update(cx, |t, _| t.online_visits = Some(count));
                    }
                    Err(error) => toast(
                        ToastKind::Error,
                        if error.is_empty() {
                            t(
                                "view.settings.toast.failed_to_refresh_online_user_count",
                                cx,
                            )
                            .to_string()
                        } else {
                            error
                        },
                        cx,
                    ),
                }
                finish(&visits_this, cx);
            },
            cx,
        );
        let count_this = this.clone();
        ops::call_async(
            &session,
            ops::instance_count,
            move |result, cx| {
                count_this.update(cx, |t, _| t.active_instances = result.ok().flatten());
                finish(&count_this, cx);
            },
            cx,
        );
    }

    /// `refreshConfigTreeData`.
    fn refresh_config(this: &Entity<Self>, cx: &mut App) {
        if this.read(cx).pending.is_some() {
            return;
        }
        this.update(cx, |t, cx| {
            t.pending = Some(Diagnostic::Config);
            cx.notify();
        });
        let session = Self::session(this, cx);
        let this = this.clone();
        ops::call_async(
            &session,
            ops::config_snapshot,
            move |result, cx| {
                this.update(cx, |t, cx| {
                    t.pending = None;
                    if let Ok(snapshot) = &result {
                        t.config = Some(snapshot.clone());
                    }
                    cx.notify();
                });
                if let Err(error) = result {
                    toast(ToastKind::Error, error, cx);
                }
            },
            cx,
        );
    }

    /// `migrateLegacyVrcxData` (`promptLegacyVrcxForceMigration`).
    fn migrate_legacy(this: &Entity<Self>, window: &mut Window, cx: &mut App) {
        let session = Self::session(this, cx);
        let handle = window.window_handle();
        ops::call_async(
            &session.clone(),
            ops::legacy_force_status,
            move |result, cx| match result {
                Err(error) => legacy_failure(handle, error, cx),
                Ok(status) => {
                    if status.get("available").and_then(Value::as_bool) != Some(true) {
                        let reason = status
                            .get("reason")
                            .and_then(Value::as_str)
                            .filter(|r| !r.is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| {
                                t(&format!("{CLEANUP}.legacy_migration_not_available"), cx)
                                    .to_string()
                            });
                        legacy_alert(handle, reason, cx);
                        return;
                    }
                    let db_path = status
                        .get("dbPath")
                        .and_then(Value::as_str)
                        .unwrap_or("%APPDATA%\\VRCX")
                        .to_string();
                    let _ = handle.update(cx, |_, window, cx| {
                        confirm(
                            Confirm {
                                details: String::new(),
                                title: t(&format!("{CLEANUP}.legacy_migration_confirm_title"), cx)
                                    .to_string(),
                                description: t_with(
                                    &format!("{CLEANUP}.legacy_migration_confirm_description"),
                                    &[("path", db_path)],
                                    cx,
                                )
                                .to_string(),
                                confirm_text: t(&format!("{CLEANUP}.legacy_migration_confirm"), cx)
                                    .to_string(),
                                cancel_text: t("common.actions.cancel", cx).to_string(),
                                destructive: true,
                            },
                            move |ok, _, cx| {
                                if ok {
                                    legacy_check_process(session, handle, cx);
                                }
                            },
                            window,
                            cx,
                        );
                    });
                }
            },
            cx,
        );
    }

    fn set_selecting(this: &Entity<Self>, selecting: bool, cx: &mut App) {
        this.update(cx, |t, cx| {
            t.selecting = selecting;
            cx.notify();
        });
    }

    /// `GameLogImportField.selectFiles`: the file dialog, then the inspected
    /// files in the import dialog.
    fn select_game_log_files(this: &Entity<Self>, window: &mut Window, cx: &mut App) {
        if this.read(cx).selecting {
            return;
        }
        Self::set_selecting(this, true, cx);
        let session = Self::session(this, cx);
        let handle = window.window_handle();
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        let this = this.clone();
        cx.spawn(async move |cx| {
            let paths: Vec<String> = match receiver.await {
                Ok(Ok(Some(paths))) => paths
                    .into_iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect(),
                Ok(Err(error)) => {
                    cx.update(|cx| {
                        Self::set_selecting(&this, false, cx);
                        game_log_failed(error.to_string(), cx);
                    });
                    return;
                }
                _ => Vec::new(),
            };
            cx.update(|cx| {
                if paths.is_empty() {
                    Self::set_selecting(&this, false, cx);
                    return;
                }
                let dialog_session = session.clone();
                ops::call(
                    &session,
                    move |host| ops::game_log_inspect(host, paths),
                    move |result, cx| {
                        Self::set_selecting(&this, false, cx);
                        match result {
                            Ok(files) => {
                                let _ = handle.update(cx, |_, window, cx| {
                                    settings_gamelog_import::open(
                                        &dialog_session,
                                        &files,
                                        window,
                                        cx,
                                    )
                                });
                            }
                            Err(error) => game_log_failed(error, cx),
                        }
                    },
                    cx,
                );
            });
        })
        .detach();
    }
}

/// The CLI `--data-dir` override blocks moving the folder: toasts why.
fn cli_override_blocked(state: &Value, cx: &mut App) -> bool {
    let blocked = state.get("cliOverride").and_then(Value::as_bool) == Some(true);
    if blocked {
        toast(
            ToastKind::Error,
            t(&format!("{ADV}.data_directory.cli_override"), cx),
            cx,
        );
    }
    blocked
}

fn game_log_failed(error: String, cx: &mut App) {
    toast(
        ToastKind::Error,
        format!("{}: {error}", t(&format!("{GAME_LOG}.failed"), cx)),
        cx,
    );
}

// ------------------------------------------------- Legacy VRCX migration

/// `showLegacyMigrationFailure`: an alert with only a close button.
fn legacy_alert(handle: gpui::AnyWindowHandle, description: String, cx: &mut App) {
    let _ = handle.update(cx, |_, window, cx| {
        let close = t("common.actions.close", cx).to_string();
        confirm(
            Confirm {
                details: String::new(),
                title: t(&format!("{CLEANUP}.legacy_migration"), cx).to_string(),
                description,
                confirm_text: close.clone(),
                cancel_text: close,
                destructive: false,
            },
            |_, _, _| {},
            window,
            cx,
        );
    });
}

fn legacy_failure(handle: gpui::AnyWindowHandle, error: String, cx: &mut App) {
    let description = t_with(
        &format!("{CLEANUP}.legacy_migration_failed"),
        &[("error", error)],
        cx,
    )
    .to_string();
    legacy_alert(handle, description, cx);
}

/// `confirmLegacyVrcxProcessState`: while the old VRCX runs, an alert whose
/// confirm forces the migration and whose other button checks again.
fn legacy_check_process(session: Entity<Session>, handle: gpui::AnyWindowHandle, cx: &mut App) {
    let next_session = session.clone();
    ops::call(
        &session,
        ops::legacy_running,
        move |result, cx| match result {
            Err(error) => legacy_failure(handle, error, cx),
            Ok(false) => legacy_request(next_session, handle, false, cx),
            Ok(true) => {
                let _ = handle.update(cx, |_, window, cx| {
                    let prefix = "message.database";
                    confirm(
                        Confirm {
                            details: String::new(),
                            title: t(&format!("{prefix}.legacy_vrcx_running_title"), cx)
                                .to_string(),
                            description: t(
                                &format!("{prefix}.legacy_vrcx_running_description"),
                                cx,
                            )
                            .to_string(),
                            confirm_text: t(&format!("{prefix}.legacy_vrcx_force_migration"), cx)
                                .to_string(),
                            cancel_text: t(&format!("{prefix}.legacy_vrcx_check_again"), cx)
                                .to_string(),
                            destructive: true,
                        },
                        move |ok, _, cx| {
                            if ok {
                                legacy_request(next_session, handle, true, cx);
                            } else {
                                legacy_check_process(next_session, handle, cx);
                            }
                        },
                        window,
                        cx,
                    );
                });
            }
        },
        cx,
    );
}

/// `appRequestLegacyVrcxForceMigration`: restarts when the runtime says so.
fn legacy_request(
    session: Entity<Session>,
    handle: gpui::AnyWindowHandle,
    allow_running: bool,
    cx: &mut App,
) {
    ops::call_async(
        &session,
        move |host| ops::legacy_force_request(host, allow_running),
        move |result, cx| match result {
            Ok(true) => cx.restart(),
            Ok(false) => toast(
                ToastKind::Warning,
                t(&format!("{CLEANUP}.legacy_migration_restart_manually"), cx),
                cx,
            ),
            Err(error) => legacy_failure(handle, error, cx),
        },
        cx,
    );
}

// ------------------------------------------------------------- Rendering

fn outline_button(id: &'static str, label: impl Into<SharedString>) -> Button {
    Button::new(id, label)
        .variant(ButtonVariant::Outline)
        .size(ButtonSize::Sm)
}

/// `Alert`: a bordered card with a title and a body.
fn alert_box(title: SharedString, body: AnyElement, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(px(2.))
        .my(px(6.))
        .px(px(10.))
        .py(px(8.))
        .rounded(radius_lg())
        .border_1()
        .border_color(p.get("border"))
        .bg(p.get("card"))
        .text_size(px(text::SM))
        .child(div().font_weight(FontWeight::MEDIUM).child(title))
        .child(div().text_color(p.get("muted-foreground")).child(body))
        .into_any_element()
}

fn plain_text(text: impl Into<SharedString>) -> AnyElement {
    div().child(text.into()).into_any_element()
}

impl AdvancedTab {
    /// `appDataDirSourceLabel`.
    fn data_dir_source_label(&self, cx: &App) -> SharedString {
        match &self.data_dir {
            Some(state) => {
                let source = state
                    .get("source")
                    .and_then(Value::as_str)
                    .unwrap_or("default");
                t(&format!("{ADV}.data_directory.source_{source}"), cx)
            }
            None => t("common.loading", cx),
        }
    }

    fn storage_card(&self, this: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let prefs = &self.prefs;
        let p = theme(cx).palette().clone();
        let state = self.data_dir.clone();
        let flag = |key: &str| {
            state
                .as_ref()
                .and_then(|s| s.get(key))
                .and_then(Value::as_bool)
                .unwrap_or(false)
        };
        let cli_override = flag("cliOverride");
        let pending_migration = flag("pendingMigration");
        let actions_disabled = cli_override || pending_migration;
        let persisted_dir = state
            .as_ref()
            .and_then(|s| s.get("persistedDir"))
            .and_then(Value::as_str)
            .is_some_and(|d| !d.is_empty());
        let current_dir = state
            .as_ref()
            .and_then(|s| s.get("currentDir"))
            .and_then(Value::as_str);

        // Data location.
        let change_this = this.clone();
        let mut buttons = div().flex().items_center().justify_end().gap(px(8.)).child(
            outline_button(
                "advanced-change-folder",
                t(&format!("{UI}.storage.change_folder"), cx),
            )
            .icon("folder-open")
            .disabled(actions_disabled)
            .on_click(move |_, window, cx| Self::open_data_dir_selector(&change_this, window, cx)),
        );
        if persisted_dir && !actions_disabled {
            let reset_this = this.clone();
            buttons = buttons.child(
                DropdownMenu::new(
                    "advanced-folder-more",
                    Button::new("advanced-folder-more-trigger", "")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::IconSm)
                        .icon("more-horizontal")
                        .title(t(&format!("{UI}.storage.more"), cx)),
                )
                .align(Align::End)
                .width(176.)
                .entry(
                    MenuItem::new(t(&format!("{UI}.storage.restore_default"), cx))
                        .on_select(move |window, cx| Self::reset_data_dir(&reset_this, window, cx)),
                ),
            );
        }
        let location = Row::new(
            prefs,
            Some("advanced.storage.data-location"),
            t(&format!("{UI}.storage.data_location"), cx),
        )
        .description(t_with(
            &format!("{ADV}.data_directory.description"),
            &[("source", self.data_dir_source_label(cx).to_string())],
            cx,
        ))
        .control_width(384.)
        .control(
            div()
                .flex()
                .flex_col()
                .items_end()
                .gap(px(8.))
                .w_full()
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .px(px(8.))
                        .py(px(4.))
                        .rounded(radius_md())
                        .border_1()
                        .border_color(p.get("border"))
                        .bg(p.alpha("muted", 40.))
                        .text_color(p.get("muted-foreground"))
                        .font_family(MONO)
                        .text_size(px(text::XS))
                        .child(settings_data_dir_migration::path_for_display(current_dir)),
                )
                .child(buttons),
        );

        let mut card = card(
            "advanced.storage",
            t(&format!("{UI}.storage.header"), cx),
            cx,
        )
        .row(location);

        if cli_override {
            card = card.child(alert_box(
                t(&format!("{ADV}.data_directory.source_cli"), cx),
                plain_text(t(&format!("{ADV}.data_directory.cli_override"), cx)),
                cx,
            ));
        }
        if pending_migration && !cli_override {
            card = card.child(alert_box(
                t("data_dir_migration.completed_title", cx),
                plain_text(t("data_dir_migration.completed_description", cx)),
                cx,
            ));
        }
        if let Some(pending) = state
            .as_ref()
            .and_then(|s| s.get("cleanupPending"))
            .filter(|v| !v.is_null())
        {
            let dismissed = pending.get("dismissed").and_then(Value::as_bool) == Some(true);
            let description = t_with(
                "data_dir_migration.cleanup.settings_description",
                &[
                    (
                        "path",
                        pending
                            .get("oldDir")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    ),
                    (
                        "size",
                        settings_data_dir_migration::format_bytes(
                            pending.get("bytes").and_then(Value::as_u64).unwrap_or(0),
                        ),
                    ),
                ],
                cx,
            );
            let (cleanup_this, dismiss_this) = (this.clone(), this.clone());
            let mut actions = div().flex().flex_wrap().gap(px(8.)).child(
                Button::new(
                    "advanced-cleanup-old",
                    t("data_dir_migration.cleanup.action", cx),
                )
                .variant(ButtonVariant::Destructive)
                .size(ButtonSize::Sm)
                .on_click(move |_, window, cx| Self::cleanup_data_dir(&cleanup_this, window, cx)),
            );
            if !dismissed {
                actions = actions.child(
                    outline_button(
                        "advanced-cleanup-dismiss",
                        t("data_dir_migration.cleanup.dismiss", cx),
                    )
                    .on_click(move |_, _, cx| Self::dismiss_data_dir_cleanup(&dismiss_this, cx)),
                );
            }
            card = card.child(alert_box(
                t("data_dir_migration.cleanup.settings_title", cx),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(description)
                    .child(actions)
                    .into_any_element(),
                cx,
            ));
        }

        // Cache sweep.
        card = card.row(
            switch_row(
                prefs,
                "advanced.storage.auto-sweep-cache",
                t(&format!("{UI}.storage.cache_header"), cx),
                "autoSweepVrchatCache",
                cx,
            )
            .description(t(&format!("{UI}.storage.cache_description"), cx)),
        );

        // Avatar data cleanup.
        let current = {
            let value = prefs.string("avatarAutoCleanup", cx);
            if AVATAR_CLEANUP.contains(&value.as_str()) {
                value
            } else {
                "Off".to_string()
            }
        };
        let options: Vec<(String, SharedString)> = AVATAR_CLEANUP
            .iter()
            .map(|value| {
                let suffix = if *value == "Off" { "off" } else { *value };
                (
                    value.to_string(),
                    t(&format!("{CLEANUP}.auto_cleanup_{suffix}"), cx),
                )
            })
            .collect();
        let (write, reset) = (prefs.clone(), prefs.clone());
        card = card.row(
            select_row(
                prefs,
                "advanced.storage.avatar-cleanup",
                t(&format!("{UI}.storage.keep_avatar_data"), cx),
                options,
                &current,
                move |value, _, cx| write.set_string("avatarAutoCleanup", value, cx),
            )
            .description(t(&format!("{UI}.storage.avatar_cleanup_description"), cx))
            .on_reset(move |_, cx| reset.reset("avatarAutoCleanup", cx)),
        );

        // Browse history retention (`BrowseHistoryRetentionField`).
        if let Some(days) = self.retention {
            let label = |days: i64, cx: &App| -> SharedString {
                match days {
                    -1 => t("browse_history.retention.off", cx),
                    0 => t("browse_history.retention.forever", cx),
                    n => t_with(
                        "browse_history.retention.days",
                        &[("count", n.to_string())],
                        cx,
                    ),
                }
            };
            let options: Vec<(String, SharedString)> = RETENTION
                .iter()
                .map(|d| (d.to_string(), label(*d, cx)))
                .collect();
            let retention_this = this.clone();
            card = card.row(
                select_row(
                    prefs,
                    "advanced.storage.browse-history-retention",
                    t("browse_history.retention.label", cx),
                    options,
                    &days.to_string(),
                    move |value, _, cx| {
                        if let Ok(next) = value.parse::<i64>() {
                            if RETENTION.contains(&next) {
                                Self::change_retention(&retention_this, next, cx);
                            }
                        }
                    },
                )
                .description(t("browse_history.retention.description", cx)),
            );
        }

        // Game log and feed history.
        let (game_log_this, feed_this) = (this.clone(), this.clone());
        let game_log_saved = !prefs.bool("gameLogDisabled", cx);
        card = card.row(
            switch_row_with(
                prefs,
                "advanced.storage.gamelog",
                t(&format!("{UI}.troubleshooting.gamelog"), cx),
                game_log_saved,
                move |checked, window, cx| {
                    Self::set_game_log_disabled(&game_log_this, !checked, window, cx)
                },
            )
            .description(t(&format!("{UI}.troubleshooting.gamelog_description"), cx)),
        );
        let feed_saved = !prefs.bool("feedPersistenceDisabled", cx);
        card = card.row(
            switch_row_with(
                prefs,
                "advanced.storage.feed-history",
                t(&format!("{UI}.troubleshooting.feed_history"), cx),
                feed_saved,
                move |checked, window, cx| {
                    Self::set_feed_persistence_disabled(&feed_this, !checked, window, cx)
                },
            )
            .description(t(
                &format!("{UI}.troubleshooting.feed_history_description"),
                cx,
            )),
        );
        card.into_any_element()
    }

    /// `renderRefreshButton`.
    fn refresh_button(
        &self,
        id: &'static str,
        kind: Diagnostic,
        label: SharedString,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Button {
        let busy = self.pending == Some(kind);
        Button::new(id, "")
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::IconSm)
            .icon("refresh-cw")
            .title(label)
            .loading(busy)
            .disabled(self.pending.is_some())
            .on_click(move |_, window, cx| on_click(window, cx))
    }

    fn troubleshooting_card(&self, this: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let prefs = &self.prefs;
        let p = theme(cx).palette().clone();
        let mut card = card(
            "advanced.troubleshooting",
            t(&format!("{UI}.troubleshooting.header"), cx),
            cx,
        )
        .description(t(&format!("{UI}.troubleshooting.description"), cx))
        .default_open(false)
        .child(section_heading(
            t("view.settings.general.logging.header", cx),
            None,
            cx,
        ))
        .row(switch_row(
            prefs,
            "advanced.troubleshooting.udon-exception-logging",
            t(&format!("{ADV}.cache_debug.udon_exception_logging"), cx),
            "udonExceptionLogging",
            cx,
        ))
        .row(switch_row(
            prefs,
            "advanced.troubleshooting.resource-load-logging",
            t("view.settings.general.logging.resource_load", cx),
            "logResourceLoad",
            cx,
        ))
        .child(section_heading(
            t(&format!("{UI}.troubleshooting.tools"), cx),
            None,
            cx,
        ));

        // Deep link registration (`DeepLinkRegistrationField`).
        if let Some(registered) = self.deep_link {
            let repair_this = this.clone();
            card = card.row(
                Row::new(
                    prefs,
                    Some("advanced.troubleshooting.deep-link-registration"),
                    t(&format!("{BEHAVIOR}.deep_link_registration"), cx),
                )
                .description(t(
                    &format!(
                        "{BEHAVIOR}.{}",
                        if registered {
                            "deep_link_registered"
                        } else {
                            "deep_link_not_registered"
                        }
                    ),
                    cx,
                ))
                .control(
                    outline_button(
                        "advanced-deep-link-repair",
                        t(&format!("{BEHAVIOR}.deep_link_repair"), cx),
                    )
                    // Disabled until the native exe handles `vrcx-0://`
                    // links: repairing would point the scheme at it and
                    // break deep links for the WebView build.
                    .disabled(self.deep_link_repairing || !NATIVE_HANDLES_DEEP_LINKS)
                    .on_click(move |_, _, cx| Self::repair_deep_link(&repair_this, cx)),
                ),
            );
        }

        // Database usage.
        let tables_this = this.clone();
        card = card.row(
            Row::new(
                prefs,
                Some("advanced.troubleshooting.database-usage"),
                t(&format!("{UI}.troubleshooting.database_usage"), cx),
            )
            .control(self.refresh_button(
                "advanced-refresh-tables",
                Diagnostic::Tables,
                t(&format!("{UI}.troubleshooting.refresh_database_usage"), cx),
                move |_, cx| Self::refresh_table_sizes(&tables_this, cx),
            )),
        );
        if let Some(sizes) = self.table_sizes.as_ref().filter(|s| is_filled_object(s)) {
            let items = TABLE_ROWS.iter().map(|(key, label)| {
                let value = match sizes.get(*key) {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Null) | None => String::new(),
                    Some(other) => other.to_string(),
                };
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .w(px(240.))
                    .child(t(&format!("{ADV}.sqlite_table_size.{label}"), cx))
                    .child(div().font_family(MONO).child(value))
            });
            card = card.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(px(24.))
                    .gap_y(px(4.))
                    .my(px(6.))
                    .p(px(12.))
                    .rounded(radius_lg())
                    .border_1()
                    .border_color(p.get("border"))
                    .text_size(px(text::SM))
                    .text_color(p.get("muted-foreground"))
                    .children(items),
            );
        }

        // Online users.
        let online_this = this.clone();
        let mut stats = div().flex().items_center().justify_end().gap(px(8.));
        if let Some(count) = self.online_visits {
            stats = stats.child(
                div()
                    .text_size(px(text::SM))
                    .text_color(p.get("muted-foreground"))
                    .child(count_text("view.profile.game_info.user_online", count, cx)),
            );
        }
        if let Some(count) = self.active_instances {
            stats = stats.child(
                div()
                    .text_size(px(text::SM))
                    .text_color(p.get("muted-foreground"))
                    .child(count_text(
                        "view.profile.game_info.instances_active",
                        count,
                        cx,
                    )),
            );
        }
        card = card.row(
            Row::new(
                prefs,
                Some("advanced.troubleshooting.online-users"),
                t(&format!("{UI}.troubleshooting.online_users"), cx),
            )
            .control_width(360.)
            .control(stats.child(self.refresh_button(
                "advanced-refresh-online",
                Diagnostic::Online,
                t(&format!("{UI}.troubleshooting.refresh_online_users"), cx),
                move |_, cx| Self::refresh_online(&online_this, cx),
            ))),
        );

        // VRChat config.
        let has_config = self.config.as_ref().is_some_and(is_filled_object);
        let config_this = this.clone();
        card = card.row(
            Row::new(
                prefs,
                Some("advanced.troubleshooting.vrchat-config"),
                t(&format!("{UI}.troubleshooting.vrchat_config"), cx),
            )
            .control(
                outline_button(
                    "advanced-config-toggle",
                    t(
                        &format!(
                            "{UI}.troubleshooting.{}",
                            if has_config {
                                "hide_config"
                            } else {
                                "view_config"
                            }
                        ),
                        cx,
                    ),
                )
                .loading(self.pending == Some(Diagnostic::Config))
                .disabled(self.pending.is_some())
                .on_click(move |_, _, cx| {
                    if has_config {
                        config_this.update(cx, |t, cx| {
                            t.config = None;
                            cx.notify();
                        });
                    } else {
                        Self::refresh_config(&config_this, cx);
                    }
                }),
            ),
        );
        if let (true, Some(config)) = (has_config, self.config.as_ref()) {
            // `JsonTreeView`: the snapshot as highlighted JSON.
            card = card.child(
                div().my(px(6.)).child(
                    CodeBlock::new(
                        "advanced-config-json",
                        serde_json::to_string_pretty(config).unwrap_or_default(),
                        "json",
                    )
                    .max_height(512.),
                ),
            );
        }
        card.into_any_element()
    }

    fn import_card(&self, this: &Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let prefs = &self.prefs;
        let (review_this, select_this) = (this.clone(), this.clone());
        card(
            "advanced.import-recovery",
            t(&format!("{UI}.import_recovery.header"), cx),
            cx,
        )
        .row(
            Row::new(
                prefs,
                Some("advanced.import-recovery.import-from-vrcx"),
                t(&format!("{UI}.import_recovery.import_from_vrcx"), cx),
            )
            .description(t(&format!("{UI}.import_recovery.description"), cx))
            .control(
                outline_button(
                    "advanced-import-vrcx",
                    t(&format!("{UI}.import_recovery.review"), cx),
                )
                .on_click(move |_, window, cx| Self::migrate_legacy(&review_this, window, cx)),
            ),
        )
        .row(
            Row::new(
                prefs,
                Some("advanced.import-recovery.gamelog-import"),
                t(&format!("{GAME_LOG}.label"), cx),
            )
            .description(t(&format!("{GAME_LOG}.description"), cx))
            .control(
                outline_button(
                    "advanced-import-gamelog",
                    t(&format!("{GAME_LOG}.select"), cx),
                )
                .disabled(self.selecting)
                .on_click(move |_, window, cx| {
                    Self::select_game_log_files(&select_this, window, cx)
                }),
            ),
        )
        .into_any_element()
    }

    /// The danger zone: a destructive section kept apart at the bottom.
    fn danger_zone(&self, session: Entity<Session>, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let row = button_row_destructive(
            &self.prefs,
            t(&format!("{UI}.danger.avatar_history"), cx),
            t("view.settings.advanced_groups.danger.cannot_be_undone", cx),
            t(&format!("{UI}.danger.delete"), cx),
            move |window, cx| settings_purge::open(&session, window, cx),
        );
        div()
            .flex()
            .flex_none()
            .flex_col()
            .w_full()
            .rounded(radius_lg())
            .border_1()
            .border_color(p.alpha("destructive", 30.))
            .child(
                div()
                    .px(px(16.))
                    .pt(px(16.))
                    .pb(px(4.))
                    .text_size(px(text::BASE))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.get("destructive"))
                    .child(t("view.settings.advanced_groups.danger.header", cx)),
            )
            .child(div().px(px(16.)).pb(px(8.)).child(row))
            .into_any_element()
    }
}

/// A JSON object with at least one entry.
fn is_filled_object(value: &Value) -> bool {
    value.as_object().is_some_and(|o| !o.is_empty())
}

/// `{count}` plural text of `view.profile.game_info.*`.
fn count_text(key: &str, count: i64, cx: &App) -> SharedString {
    vrcx_0_native_kit::i18n::t_count(key, count, &[], cx)
}

/// The purge row: a destructive button with a trash icon.
fn button_row_destructive(
    prefs: &Prefs,
    label: SharedString,
    description: SharedString,
    button_label: SharedString,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Row {
    Row::new(
        prefs,
        Some("advanced.usage-data.purge-avatar-history"),
        label,
    )
    .description(description)
    .control(
        Button::new("advanced-purge-avatar-history", button_label)
            .variant(ButtonVariant::Destructive)
            .size(ButtonSize::Sm)
            .icon("trash-2")
            .on_click(move |_, window, cx| on_click(window, cx)),
    )
}

impl Render for AdvancedTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let session = self.env.session.clone();
        if self.table_sizes.is_some() && self.table_sizes_user != session.read(cx).user_id.as_ref()
        {
            self.table_sizes = None;
        }
        if self.data_dir_seen.changed() {
            let tab = this.clone();
            cx.defer(move |cx| Self::refresh_data_dir(&tab, |_, _| {}, cx));
        }
        if self.visit.reopened() {
            let tab = this.clone();
            cx.defer(move |cx| {
                Self::refresh_data_dir(&tab, |_, _| {}, cx);
                Self::load_retention(&tab, cx);
                Self::load_deep_link(&tab, cx);
            });
        }
        tab_page(
            "settings-advanced",
            [
                self.storage_card(&this, cx),
                self.troubleshooting_card(&this, cx),
                self.import_card(&this, cx),
                self.danger_zone(session, cx),
            ],
        )
    }
}
