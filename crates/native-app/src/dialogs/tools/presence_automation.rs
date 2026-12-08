//! Presence automation (`presence-automation/`): `presence-schedule`, `presence-room-rules` and `presence-invite-requests` open its tabs, by `key`.
//!
//! Stub: being ported.

use gpui::{App, Entity, Window};

use crate::session::Session;

/// Opens the dialog.
pub fn open(session: &Entity<Session>, key: &str, window: &mut Window, cx: &mut App) {
    let _ = (session, key, window, cx);
}
