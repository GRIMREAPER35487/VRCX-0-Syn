//! The system dialogs and startup hosts of `components/hosts/SystemDialogsHost.tsx`
//! that the native shell did not have: the changelog (and the post-update
//! toast), the open source notices, the updater, the database upgrade and
//! maintenance dialogs, and the data folder cleanup host.
//!
//! The data folder migration dialog is `dialogs::settings_data_dir_migration`;
//! the proxy, shortcut, launch options and the other system dialogs live
//! with their own settings pages.
//!
//! The shell calls [`on_startup`] once the runtime snapshot is in
//! (`backendRuntimeSnapshotHydrated`). The dialogs open through
//! [`open_changelog`], [`open_open_source_notice`] and [`open_updater`];
//! the database flow starts only from [`database_upgrade::initialize`].
//!
//! The startup maintenance and failure hosts: the registry backup
//! maintenance and its restore prompt (`registry_maintenance`), the last
//! profile restore's result (`profile_restore_result`), the SQLite error
//! dialogs (`sqlite_error`, [`report_sqlite_error`]) and the boot failure
//! message (`startup_failure`, called by `main`).

mod about;
mod changelog;
pub(crate) mod changelog_model;
mod data_dir_cleanup;
pub mod database_upgrade;
mod open_source;
mod profile_restore_result;
pub mod registry_maintenance;
pub mod sqlite_error;
pub mod startup_failure;
mod updater;

use gpui::{App, Entity, Window};
use vrcx_0_native_kit::panels::Toaster;

use crate::entity::actions::EntityActions;
use crate::session::Session;

/// `VERSION`: the running build's version.
pub fn current_version() -> String {
    crate::platform::app_version().to_string()
}

/// The app's toaster (`toastManager`).
fn toaster(cx: &App) -> Option<Entity<Toaster>> {
    cx.try_global::<EntityActions>()
        .and_then(|actions| actions.toaster.clone())
}

/// `modalStore.alert`: a notice with one way to close it. `done` runs once
/// it is closed. (The shell's modal host has no one-button alert; this is
/// its confirm with a close label on both buttons.)
pub(crate) fn alert(
    title: String,
    description: String,
    done: impl FnOnce(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let close = vrcx_0_native_kit::i18n::t("common.actions.close", cx).to_string();
    crate::entity::modal::confirm(
        crate::entity::modal::Confirm {
            details: String::new(),
            title,
            description,
            confirm_text: close.clone(),
            cancel_text: close,
            destructive: false,
        },
        move |_, window, cx| done(window, cx),
        window,
        cx,
    );
}

/// Runs `f` on the main window (in front or not), for a task that has only
/// `cx`.
pub(crate) fn with_window(cx: &mut App, f: impl FnOnce(&mut Window, &mut App)) {
    let Some(handle) = crate::platform::main_window::current(cx)
        .or_else(|| cx.active_window())
        .or_else(|| cx.windows().into_iter().next())
    else {
        return;
    };
    let _ = handle.update(cx, |_, window, cx| f(window, cx));
}

/// `notifySQLiteError` + `bindSQLiteErrorDialogService`: shows the SQLite
/// error dialog when `message` is a database error (malformed, disk full,
/// locked, I/O), once a minute per kind. Returns whether a dialog opened.
/// Call it where a backend call's error text is surfaced.
pub fn report_sqlite_error(message: &str, cx: &mut App) -> bool {
    sqlite_error::report_error(message, None, cx)
}

/// What `SystemDialogsHost` runs once after the runtime snapshot is in:
/// `PostUpdateChangelogToastHost` (the changelog dialog or its toast after an
/// update), `DataDirCleanupHost` (the folder change result and the cleanup
/// offer), `ProfileRestoreResultHost` (the result of the last profile
/// restore), the startup registry backup maintenance
/// (`runStartupMaintenance`). `UpdateAvailableToastHost` is
/// `platform::app_update::sync_toast`, driven by the update events.
///
/// Nothing here changes data until the user answers a prompt; the registry
/// maintenance may write a registry backup file, as the web's does.
pub fn on_startup(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    changelog::post_update_toast(session, window, cx);
    data_dir_cleanup::on_startup(session, cx);
    profile_restore_result::on_startup(session, window, cx);
    registry_maintenance::on_startup(session, cx);
}

/// `ChangelogDialog` (the Help menu's Changelog item). `target_version`
/// opens the notes of that version first; empty shows the newest.
pub fn open_changelog(
    session: &Entity<Session>,
    target_version: &str,
    window: &mut Window,
    cx: &mut App,
) {
    changelog::open(session, target_version, window, cx);
}

/// `OpenSourceNoticeDialog` (the About card's open source notices).
pub fn open_open_source_notice(window: &mut Window, cx: &mut App) {
    open_source::open(window, cx);
}

/// `AboutVrcxDialog` (the app menu's About item).
pub fn open_about(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    about::open(session, window, cx);
}

/// `UpdaterDialog`.
pub fn open_updater(window: &mut Window, cx: &mut App) {
    updater::open(window, cx);
}

#[cfg(test)]
mod version_tests {
    /// The post-update changelog compares this with the last started
    /// version, so it must be the release version from `app.json`, not the
    /// crate's `0.1.0`.
    #[test]
    fn current_version_is_the_release_version() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../../../app.json")).unwrap();
        assert_eq!(super::current_version(), conf["version"].as_str().unwrap());
        assert_ne!(super::current_version(), env!("CARGO_PKG_VERSION"));
    }
}
