//! The invite message dialogs (`InviteMessageDialog.tsx`, `invite-message/`): edit the invite messages, and pick one to send.
//!
//! Stub: being ported.

use gpui::{App, Entity, Window};

use crate::session::Session;

/// Opens the dialog.
pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let _ = (session, window, cx);
}
