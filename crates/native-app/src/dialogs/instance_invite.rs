//! The invite-to-instance dialog (`InstanceInviteDialog.tsx`): pick friends
//! to invite to a location.
//!
//! Stub: being ported.
#![allow(dead_code)]

use gpui::{App, Entity, Window};

use crate::session::Session;

/// What the dialog invites to (`location`, `launchToken`, `worldName`,
/// `endpoint`).
#[derive(Clone, Debug, Default)]
pub struct InviteTarget {
    pub location: String,
    pub launch_token: String,
    pub world_name: String,
    pub endpoint: String,
}

/// Opens the dialog.
pub fn open(session: &Entity<Session>, target: InviteTarget, window: &mut Window, cx: &mut App) {
    let _ = (session, target, window, cx);
}
