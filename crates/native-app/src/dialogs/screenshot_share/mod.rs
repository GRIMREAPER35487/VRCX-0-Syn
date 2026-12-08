//! The screenshot share and print dialogs (`features/tools/screenshot-share/`):
//! send screenshots to Discord webhooks (`ScreenshotShareMenu`,
//! `ScreenshotShareDialog`, `ScreenshotShareTargetsDialog`) and make framed
//! prints (`ScreenshotPrintButton`, `ScreenshotPrintDialog`).
//!
//! The screenshot page and the world dialog's Screenshots tab call the
//! openers below; until they are wired, most of them have no caller.
//!
//! - [`open_share`] / [`open_share_many`]: the send dialog for screenshots.
//! - [`open_print`]: the print (frame) dialog.
//! - [`open_targets`]: the webhooks dialog.
//! - [`share_menu`]: the toolbar's Send to Discord split button.
//! - [`print_button`]: the toolbar's Add frame button.
#![allow(dead_code)]

use gpui::{App, Entity, Window};

use crate::session::Session;

mod caption;
mod menu;
mod messages;
mod options;
mod print_dialog;
mod raster;
mod service;
mod share_dialog;
mod state;
mod targets_dialog;
mod ui;

#[allow(unused_imports)]
pub(crate) use menu::{print_button, share_menu};

/// Opens the share dialog for a screenshot file (the webhooks dialog first
/// when none is set up yet, as the Send button does).
pub fn open_share(session: &Entity<Session>, path: &str, window: &mut Window, cx: &mut App) {
    open_share_many(session, vec![path.to_string()], window, cx);
}

/// [`open_share`] for several screenshots.
pub fn open_share_many(
    session: &Entity<Session>,
    paths: Vec<String>,
    window: &mut Window,
    cx: &mut App,
) {
    when_targets_loaded(session, window, cx, move |session, window, cx| {
        if state::store(cx).read(cx).targets.is_empty() {
            targets_dialog::open(session, window, cx);
        } else {
            share_dialog::open(session, paths, None, window, cx);
        }
    });
}

/// Opens the print (frame) dialog for `paths` (`ScreenshotPrintButton`).
pub fn open_print(
    session: &Entity<Session>,
    paths: Vec<String>,
    window: &mut Window,
    cx: &mut App,
) {
    print_dialog::open(session, paths, window, cx);
}

/// Opens the webhooks dialog (Manage webhooks).
pub fn open_targets(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    targets_dialog::open(session, window, cx);
}

/// The share dialog with `target_id` selected (a webhook in the menu).
pub(crate) fn open_share_dialog(
    session: &Entity<Session>,
    paths: Vec<String>,
    target_id: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    when_targets_loaded(session, window, cx, move |session, window, cx| {
        share_dialog::open(session, paths, target_id, window, cx);
    });
}

/// `sendQuick`: the webhooks dialog when there are none, the share dialog
/// when none is starred, else straight to every starred webhook.
pub(crate) fn quick_send(
    session: &Entity<Session>,
    paths: Vec<String>,
    window: &mut Window,
    cx: &mut App,
) {
    when_targets_loaded(session, window, cx, move |session, window, cx| {
        let store = state::store(cx);
        let (any, quick) = {
            let store = store.read(cx);
            (!store.targets.is_empty(), store.quick_targets())
        };
        if !any {
            targets_dialog::open(session, window, cx);
        } else if quick.is_empty() {
            share_dialog::open(session, paths, None, window, cx);
        } else {
            service::share_screenshots(session, paths, quick, None, cx);
        }
    });
}

/// Runs `then` once the webhooks are loaded (`loadScreenshotShareTargets`).
fn when_targets_loaded(
    session: &Entity<Session>,
    window: &mut Window,
    cx: &mut App,
    then: impl FnOnce(&Entity<Session>, &mut Window, &mut App) + 'static,
) {
    if state::store(cx).read(cx).loaded {
        then(session, window, cx);
        return;
    }
    let (handle, session) = (window.window_handle(), session.clone());
    service::ensure_targets(&session.clone(), cx, move |cx| {
        let _ = handle.update(cx, |_, window, cx| then(&session, window, cx));
    });
}
