//! The assistant dialog (`AssistantDialog.tsx`), from the title bar.
//!
//! Stub: being ported.

use gpui::{App, Entity, Window};

use crate::session::Session;

/// Opens the dialog.
pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let _ = (session, window, cx);
}
