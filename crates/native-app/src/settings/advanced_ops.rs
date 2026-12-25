//! Backend calls of the Advanced tab and its dialogs, as plain functions over
//! the session's backend: each runs on the runtime and hands its result to a
//! callback on the UI thread. Results come back as `serde_json::Value`s in
//! the TSX bindings' camelCase shapes (`AppDataDirState`, `DataDirMigration*`,
//! `GameLogImportFile`, ...), so the views read them like the TSX does.
//!
//! Commands mirrored: `app__database_maintenance_table_sizes_get`,
//! `app__vrchat_auth_visits_get`, `app__vrchat_instance_count_get`,
//! `app__vrchat_auth_config_refresh`, `app__get_app_data_dir_state`,
//! `app__plan/request/cancel_data_dir_migration`, `app__cleanup_migrated_data_dir`,
//! `app__dismiss_data_dir_cleanup`, `app__browse_history_retention_days_*`,
//! `app__avatar_feed_history_cleanup`, `app__game_log_import*`,
//! `app__game_log_persistence_set_disabled`, `app__feed_persistence_set_disabled`,
//! `app__get_legacy_vrcx_force_migration_status`, `app__is_legacy_vrcx_running`,
//! `app__request_legacy_vrcx_force_migration` and
//! `app__deep_link_registration_status/repair`.

use std::future::Future;
use std::sync::Arc;

use gpui::{App, Entity};
use serde_json::{json, Value};
use vrcx_0_runtime_host_desktop::{
    DesktopRuntimeHostState, LegacyMigrationLifecycle, LegacyMigrationRequestMode,
};

use crate::session::Session;

pub type Host = DesktopRuntimeHostState;

/// Runs `f` on the runtime's blocking pool, then `done` with its result.
pub fn call<T, F>(
    session: &Entity<Session>,
    f: F,
    done: impl FnOnce(Result<T, String>, &mut App) + 'static,
    cx: &mut App,
) where
    T: Send + 'static,
    F: FnOnce(&Host) -> Result<T, String> + Send + 'static,
{
    let backend = session.read(cx).backend.clone();
    cx.spawn(async move |cx| {
        let result = match backend {
            Some(backend) => backend
                .call(f)
                .await
                .unwrap_or_else(|| Err("runtime stopped".into())),
            None => Err("not signed in".into()),
        };
        cx.update(|cx| done(result, cx));
    })
    .detach();
}

/// Runs the async `f` on the runtime, then `done` with its result.
pub fn call_async<T, F, Fut>(
    session: &Entity<Session>,
    f: F,
    done: impl FnOnce(Result<T, String>, &mut App) + 'static,
    cx: &mut App,
) where
    T: Send + 'static,
    F: FnOnce(Arc<Host>) -> Fut + Send + 'static,
    Fut: Future<Output = Result<T, String>> + Send + 'static,
{
    let backend = session.read(cx).backend.clone();
    cx.spawn(async move |cx| {
        let result = match backend {
            Some(backend) => backend
                .call_async(f)
                .await
                .unwrap_or_else(|| Err("runtime stopped".into())),
            None => Err("not signed in".into()),
        };
        cx.update(|cx| done(result, cx));
    })
    .detach();
}

fn err<E: std::fmt::Display>(error: E) -> String {
    error.to_string()
}

// ------------------------------------------------------- VRChat responses

/// `unwrapVrchatResponse`: the parsed body of a 2xx response, else the
/// API's error message.
fn response_json(status: i32, data: &str, fallback: &str) -> Result<Value, String> {
    let json = serde_json::from_str::<Value>(data).ok();
    if (200..300).contains(&status) {
        return Ok(json.unwrap_or(Value::Null));
    }
    let message = json
        .as_ref()
        .and_then(|j| j.get("error"))
        .and_then(|e| {
            e.as_str()
                .map(str::to_string)
                .or_else(|| e.get("message").and_then(Value::as_str).map(str::to_string))
        })
        .filter(|m| !m.trim().is_empty());
    Err(message.unwrap_or_else(|| format!("{fallback} ({status})")))
}

/// `vrchatAuthRepository.getOnlineVisits`: the online user count.
pub async fn online_visits(host: Arc<Host>) -> Result<i64, String> {
    let response = host.vrchat_remote().visits().await.map_err(err)?;
    let json = response_json(response.status, &response.data, "VRChat request failed")?;
    Ok(json
        .as_f64()
        .or_else(|| json.as_str().and_then(|s| s.parse().ok()))
        .map(|n| n as i64)
        .unwrap_or(0))
}

/// `appVrchatInstanceCountGet`: the active instance count (`instances`).
pub async fn instance_count(host: Arc<Host>) -> Result<Option<i64>, String> {
    let response = host.vrchat_remote().instance_count().await.map_err(err)?;
    let json = response_json(response.status, &response.data, "VRChat request failed")?;
    Ok(json
        .get("instances")
        .and_then(Value::as_f64)
        .map(|n| n as i64))
}

/// `loadVrchatConfigSnapshot({ force: true })`.
pub async fn config_snapshot(host: Arc<Host>) -> Result<Value, String> {
    let response = host.vrchat_config().refresh().await.map_err(err)?;
    let json = response_json(response.status, &response.data, "VRChat request failed")?;
    Ok(if json.is_object() { json } else { json!({}) })
}

// ------------------------------------------------------------- Database

/// `appDatabaseMaintenanceTableSizesGet`.
pub fn table_sizes(host: &Host, user_id: String) -> Result<Value, String> {
    let sizes = host
        .local_data()
        .maintenance_table_sizes(user_id)
        .map_err(err)?;
    serde_json::to_value(sizes).map_err(err)
}

/// `appBrowseHistoryRetentionDaysGet`.
pub fn retention_get(host: &Host) -> Result<i64, String> {
    host.local_data()
        .browse_history_retention_days_get()
        .map_err(err)
}

/// `appBrowseHistoryRetentionDaysSet`.
pub fn retention_set(host: &Host, days: i64) -> Result<i64, String> {
    host.local_data()
        .browse_history_retention_days_set(days)
        .map_err(err)
}

/// `appGameLogPersistenceSetDisabled`.
pub fn game_log_disabled_set(host: &Host, disabled: bool) -> Result<(), String> {
    host.set_game_log_persistence_disabled(disabled)
        .map_err(err)
}

/// `appFeedPersistenceSetDisabled`.
pub fn feed_persistence_disabled_set(host: &Host, disabled: bool) -> Result<(), String> {
    host.local_data()
        .set_feed_persistence_disabled(disabled)
        .map_err(err)
}

/// `appAvatarFeedHistoryCleanup`: `{ deletedRows, status, optimizationError }`.
pub fn avatar_feed_cleanup(host: &Host, cutoff: Option<String>) -> Result<Value, String> {
    let outcome = host
        .local_data()
        .cleanup_avatar_feed_history(cutoff)
        .map_err(err)?;
    serde_json::to_value(outcome).map_err(err)
}

// ------------------------------------------------------------ Data folder

/// `getAppDataDirState`.
pub fn data_dir_state(host: &Host) -> Result<Value, String> {
    serde_json::to_value(host.data_dir().state().map_err(err)?).map_err(err)
}

/// `planDataDirMigration`.
pub fn data_dir_plan(host: &Host, path: String) -> Result<Value, String> {
    serde_json::to_value(host.data_dir().plan(path).map_err(err)?).map_err(err)
}

/// `requestDataDirMigration`; `mode` is `migrate`, `adoptExisting` or
/// `freshStart`. The outcome is `{ accepted, status, error }`, plus
/// `databaseClosed`: a move that got as far as the copy leaves the database
/// closed until the app restarts, whether or not it then succeeded.
pub fn data_dir_request(host: &Host, path: String, mode: &str) -> Result<Value, String> {
    let mode = serde_json::from_value(json!(mode)).map_err(err)?;
    let outcome = host.data_dir().request_migration(path, mode).map_err(err)?;
    let mut outcome = serde_json::to_value(outcome).map_err(err)?;
    // Loading the preferences reads the database, so it fails when closed.
    outcome["databaseClosed"] = json!(host.preferences_load().is_err());
    Ok(outcome)
}

/// `cancelDataDirMigration`.
pub fn data_dir_cancel(host: &Host) -> Result<Value, String> {
    serde_json::to_value(host.data_dir().request_cancel()).map_err(err)
}

/// `app__data_dir_migration_current_status`.
pub fn data_dir_status(host: &Host) -> Result<Value, String> {
    serde_json::to_value(host.data_dir().current_status()).map_err(err)
}

/// `cleanupMigratedDataDir`.
pub fn data_dir_cleanup(host: &Host) -> Result<(), String> {
    host.data_dir().cleanup_migrated_data().map_err(err)?;
    Ok(())
}

/// `dismissDataDirCleanup`.
pub fn data_dir_dismiss_cleanup(host: &Host) -> Result<(), String> {
    host.data_dir().dismiss_cleanup().map_err(err)
}

// ----------------------------------------------------- Legacy VRCX import

/// The restart is the UI's job (it runs on `true`): the runtime asks the
/// lifecycle to stop and restart, which here only notes the request.
struct NoteRestart;

impl LegacyMigrationLifecycle for NoteRestart {
    fn stop_runtime_services(&self) {}
    fn request_restart(&self) {}
}

/// `appGetLegacyVrcxForceMigrationStatus`: `{ available, reason, dbPath, .. }`.
pub async fn legacy_force_status(host: Arc<Host>) -> Result<Value, String> {
    let status = host.legacy_migration().force_status().await.map_err(err)?;
    serde_json::to_value(status).map_err(err)
}

/// `appIsLegacyVrcxRunning`.
pub fn legacy_running(host: &Host) -> Result<bool, String> {
    Ok(host.legacy_migration().is_legacy_vrcx_running())
}

/// `appRequestLegacyVrcxForceMigration`: whether the app should restart now.
pub async fn legacy_force_request(host: Arc<Host>, allow_running: bool) -> Result<bool, String> {
    host.legacy_migration()
        .request(
            LegacyMigrationRequestMode::Force,
            allow_running,
            Arc::new(NoteRestart),
        )
        .await
        .map_err(err)
}

// --------------------------------------------------------- Game log import

/// `appGameLogImportSelectFiles` after the file dialog: the picked files,
/// registered for reading and inspected.
pub fn game_log_inspect(host: &Host, paths: Vec<String>) -> Result<Value, String> {
    for path in &paths {
        host.register_host_file_access(path);
    }
    let running = host.is_game_running();
    let files = host
        .local_data()
        .game_log_import_inspect(paths, running)
        .map_err(err)?;
    serde_json::to_value(files).map_err(err)
}

/// `appGameLogImport(paths, consent)`.
pub fn game_log_import(
    host: &Host,
    paths: Vec<String>,
    unverified_account: bool,
    account_mismatch: bool,
) -> Result<Value, String> {
    for path in &paths {
        host.ensure_host_read_allowed(path).map_err(err)?;
    }
    let consent = serde_json::from_value(json!({
        "unverifiedAccount": unverified_account,
        "accountMismatch": account_mismatch,
    }))
    .map_err(err)?;
    let running = host.is_game_running();
    let files = host
        .local_data()
        .game_log_import(paths, consent, running)
        .map_err(err)?;
    serde_json::to_value(files).map_err(err)
}

// ----------------------------------------------------- Deep link (vrcx-0:)

/// `appDeepLinkRegistrationStatus`: `None` where the platform has no
/// registration to show. On Windows the `vrcx-0` scheme's open command in
/// `HKCU\Software\Classes` is compared with this executable, as the
/// deep-link plugin does.
pub fn deep_link_status() -> Option<bool> {
    #[cfg(windows)]
    {
        windows_link::status()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// `appDeepLinkRegistrationRepair`: registers this executable, then
/// returns the new status.
pub fn deep_link_repair() -> Result<Option<bool>, String> {
    #[cfg(windows)]
    {
        windows_link::register()?;
        Ok(windows_link::status())
    }
    #[cfg(not(windows))]
    {
        Ok(None)
    }
}

#[cfg(windows)]
mod windows_link {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const KEY: &str = r"HKCU\Software\Classes\vrcx-0";
    /// `CREATE_NO_WINDOW`.
    const NO_WINDOW: u32 = 0x0800_0000;

    fn reg(args: &[&str]) -> Result<String, String> {
        let output = Command::new("reg")
            .args(args)
            .creation_flags(NO_WINDOW)
            .output()
            .map_err(|e| e.to_string())?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
        }
    }

    fn command_line() -> Result<String, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        Ok(format!("\"{}\" \"%1\"", exe.display()))
    }

    pub fn status() -> Option<bool> {
        let expected = command_line().ok()?.to_lowercase();
        let key = format!(r"{KEY}\shell\open\command");
        Some(
            reg(&["query", &key, "/ve"])
                .map(|out| out.to_lowercase().contains(&expected))
                .unwrap_or(false),
        )
    }

    pub fn register() -> Result<(), String> {
        let command = command_line()?;
        reg(&["add", KEY, "/ve", "/d", "URL:vrcx-0", "/f"])?;
        reg(&["add", KEY, "/v", "URL Protocol", "/d", "", "/f"])?;
        reg(&[
            "add",
            &format!(r"{KEY}\shell\open\command"),
            "/ve",
            "/d",
            &command,
            "/f",
        ])?;
        Ok(())
    }
}
