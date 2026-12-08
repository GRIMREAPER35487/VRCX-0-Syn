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

mod about;
mod changelog;
mod changelog_model;
mod data_dir_cleanup;
pub mod database_upgrade;
mod open_source;
mod updater;

use gpui::{App, Entity, Window};
use vrcx_0_native_kit::panels::Toaster;

use crate::entity::actions::EntityActions;
use crate::session::Session;

/// `VERSION`: the running build's version.
pub fn current_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// The app's toaster (`toastManager`).
fn toaster(cx: &App) -> Option<Entity<Toaster>> {
    cx.try_global::<EntityActions>()
        .and_then(|actions| actions.toaster.clone())
}

/// What `SystemDialogsHost` runs once after the runtime snapshot is in:
/// `PostUpdateChangelogToastHost` (the changelog dialog or its toast after an
/// update), `DataDirCleanupHost` (the folder change result and the cleanup
/// offer) and `UpdateAvailableToastHost`, which has nothing to show in this
/// build (its updates are disabled, so `shouldShowUpdateUi` is never true).
///
/// Nothing here changes data until the user answers a prompt.
pub fn on_startup(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    changelog::post_update_toast(session, window, cx);
    data_dir_cleanup::on_startup(session, cx);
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

/// `UpdaterDialog` (the update-check-disabled build's variant).
pub fn open_updater(window: &mut Window, cx: &mut App) {
    updater::open(window, cx);
}
