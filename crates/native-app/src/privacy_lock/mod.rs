//! The privacy lock (`features/privacy-lock`): the overlay over the shell
//! while locked, and its password dialogs.
//!
//! Stub: being ported.

use gpui::{AnyElement, App, Entity, Window};

use crate::session::Session;

/// The lock overlay (`PrivacyLockOverlay`), drawn over the shell while the
/// app is locked; `None` while unlocked.
pub fn overlay(session: &Entity<Session>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let _ = (session, window, cx);
    None
}
