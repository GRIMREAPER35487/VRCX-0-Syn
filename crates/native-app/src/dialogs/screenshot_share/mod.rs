//! The screenshot share and print dialogs (`features/tools/screenshot-share/`):
//! send screenshots to Discord webhooks (`ScreenshotShareMenu`,
//! `ScreenshotShareDialog`, `ScreenshotShareTargetsDialog`) and make framed
//! prints (`ScreenshotPrintButton`, `ScreenshotPrintDialog`).
//!
//! The screenshot page calls the openers below (the world dialog's
//! Screenshots tab has no share or print UI in the TSX).
//!
//! - [`open_print`]: the print (frame) dialog.
//! - [`open_targets`]: the webhooks dialog.
//! - [`share_menu`]: the toolbar's Send to Discord split button.
//! - [`print_button`]: the toolbar's Add frame button.

use gpui::{App, Entity, Window};

use crate::session::Session;

mod caption;
mod menu;
mod messages;
mod options;
mod print_dialog;
mod raster;
mod service;
mod shaping;
mod share_dialog;
mod state;
mod targets_dialog;
mod ui;

pub(crate) use menu::{print_button, share_menu};
pub(crate) use ui::check_row;

/// Opens the print (frame) dialog for `paths` (`ScreenshotPrintButton`).
pub fn open_print(
    session: &Entity<Session>,
    paths: Vec<String>,
    window: &mut Window,
    cx: &mut App,
) {
    print_dialog::open(session, paths, window, cx);
}

/// `copyScreenshotPrint(path)` with the saved options and no extra content
/// (the screenshot page's Ctrl+Shift+C).
pub fn copy_saved_print(session: &Entity<Session>, path: String, cx: &mut App) {
    let options = service::load_print_options(session, cx);
    let session = session.clone();
    cx.spawn(async move |cx| match options.await {
        Ok(options) => cx.update(|cx| {
            service::copy_print(
                &session,
                path,
                options,
                caption::PrintContent::default(),
                cx,
            )
        }),
        Err(error) => cx.update(|cx| service::print_failed(&error, cx)),
    })
    .detach();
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
