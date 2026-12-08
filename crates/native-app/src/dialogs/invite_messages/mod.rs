//! The invite message dialogs (`InviteMessageDialog.tsx`, `invite-message/`):
//! edit the invite message templates, and pick one to send.
//!
//! [`open`] is the tools' `edit-invite-messages` dialog
//! (`InviteMessageTemplatesDialog`). [`pick::open`] is `InviteMessageDialog`
//! (choose a template and use it). [`InviteMessagePicker`] is the popover
//! picker the user dialog and the notifications put in their forms.
//!
//! Editing a template calls VRChat's message edit API
//! (`appVrchatToolsInviteMessageEdit`): only a click on Save in the editor
//! sends it.

mod list;
mod messages;
mod model;
pub(crate) mod pick;
mod picker;
mod templates;
mod translator;

use gpui::{App, Entity, Window};

use crate::session::Session;

#[allow(unused_imports)]
pub(crate) use model::{InviteMessageRow, InviteMessageUse};
#[allow(unused_imports)]
pub(crate) use picker::InviteMessagePicker;

/// Opens the dialog that edits the invite message templates.
pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    templates::open(session, window, cx);
}
