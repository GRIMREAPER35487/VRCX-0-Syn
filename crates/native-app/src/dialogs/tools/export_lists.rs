//! The list exports (`ExportListDialogs.tsx`): `export-discord-names`, `export-friends-list` and `export-avatars-list`, by `key`.
//!
//! Stub: being ported.

use gpui::{App, Entity, Window};

use crate::session::Session;

/// Opens the dialog.
pub fn open(session: &Entity<Session>, key: &str, window: &mut Window, cx: &mut App) {
    let _ = (session, key, window, cx);
}
